//! The world folder on a real file system, in a temporary folder per test: creation, reopening,
//! every refusal, the lock, the atomic write. Plus the pure helpers (names, hash, date).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use game_content::config::{ConfigOrigin, Sourced};
use game_content::modes::{ModeRules, ModeTable};
use game_voxel::{BlockRegistry, ChunkPos};
use game_worldgen::{GENERATOR_VERSION, WorldGenerator};

use super::meta::{fnv1a64, format_utc, snapshot_hash_with};
use super::*;
use crate::env;
use crate::test_support::{TempDir, shipped_content};

const NAME: &str = "test_world";
const NOW: &str = "2026-12-10T12:00:00Z";

/// The shipped packs' world generator with `text` instead of the shipped file.
fn pack_with(registry: &BlockRegistry, text: String) -> PackWorldgen {
    let settings = game_content::worldgen::load_worldgen(&text, registry).unwrap();
    PackWorldgen {
        pack: game_content::test_support::GAME_PACK_ID.to_owned(),
        packs: WorldPacks::default(),
        on_death: OnDeath::Drop,
        path: PathBuf::from("content/mossholm_survival/world/worldgen.ron"),
        merged: Ok(settings.clone()),
        settings,
        text,
        rules: game_content::blocks::ServerRules {
            fluids: game_content::test_support::shipped_fluids(),
            ..Default::default()
        },
        content: WorldContent {
            modes: modes(),
            ..WorldContent::default()
        },
        fragments: Vec::new(),
    }
}

/// `a:free`, whose blocks are free, and `a:plain`, which a new world has.
fn modes() -> ModeTable {
    let free = ModeRules {
        free_blocks: true,
        ..ModeRules::default()
    };
    let named = vec![
        ("a:free".to_owned(), free),
        ("a:plain".to_owned(), ModeRules::default()),
    ];
    ModeTable::new(named, Some(1)).unwrap()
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
    open_with_cheats(
        dir,
        seed,
        &Sourced::new(false, ConfigOrigin::Default),
        pack,
        registry,
    )
}

fn open_with_cheats(
    dir: &Path,
    seed: &Sourced<u64>,
    allow_cheats: &Sourced<bool>,
    pack: &PackWorldgen,
    registry: &BlockRegistry,
) -> Result<OpenedWorld, WorldFolderError> {
    open_or_create(&WorldRequest {
        worlds_dir: dir,
        name: NAME,
        display_name: None,
        existing_only: false,
        seed,
        allow_cheats,
        on_death: &Sourced::new(None, ConfigOrigin::Default),
        mode: &Sourced::new(None, ConfigOrigin::Default),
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
    let temp = TempDir::new("world", "reopen");
    let (registry, pack) = shipped_content();
    let seed = Sourced::new(42, ConfigOrigin::file("server.ron"));
    let created = open(&temp.0, &seed, &pack, &registry).unwrap();
    assert!(created.created);
    assert_eq!(created.meta.seed, 42);
    assert_eq!(created.meta.name, NAME);
    assert_eq!(created.meta.created_utc, NOW);
    assert_eq!(created.meta.worldgen_algorithm, GENERATOR_VERSION);
    assert_eq!(created.meta.worldgen, pack.text);
    let hash = snapshot_hash_with(&pack.text, &[], &created.meta.fluid_spread);
    assert_eq!(created.meta.worldgen_hash, hash);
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
    let reopened = WorldGenerator::with_fluids(
        reopened.meta.seed,
        &reopened.worldgen,
        &registry,
        &pack.rules.fluids,
    )
    .unwrap();
    let fresh =
        WorldGenerator::with_fluids(42, &pack.settings, &registry, &pack.rules.fluids).unwrap();
    assert_eq!(reopened.generate_chunk(pos), fresh.generate_chunk(pos));
}

#[test]
fn tuning_the_pack_does_not_change_an_existing_world() {
    let temp = TempDir::new("world", "tuning");
    let (registry, pack) = shipped_content();
    drop(open(&temp.0, &default_seed(1), &pack, &registry).unwrap());
    // The world opens with its own snapshot, and a new one takes the pack's.
    let tuned = pack_with(
        &registry,
        pack.text.replacen("sea_level: 0,", "sea_level: 1,", 1),
    );
    assert_ne!(tuned.settings, pack.settings);
    let world = open(&temp.0, &default_seed(1), &tuned, &registry).unwrap();
    assert_eq!(world.meta.worldgen, pack.text);
    assert_eq!(world.worldgen, pack.settings);
    let other = TempDir::new("world", "tuning_new");
    let new = open(&other.0, &default_seed(1), &tuned, &registry).unwrap();
    assert_eq!(new.worldgen, tuned.settings);
}

/// The groups that the packs of today put a world's biomes in are known beside its land, which keeps what it was
/// made with.
#[test]
fn a_world_made_before_its_biomes_had_tags_knows_those_of_today() {
    let temp = TempDir::new("world", "tags");
    let (registry, pack) = shipped_content();
    drop(open(&temp.0, &default_seed(1), &pack, &registry).unwrap());
    let i = (pack
        .settings
        .biomes
        .iter()
        .position(|b| b.name == "core:mountains"))
    .unwrap();
    let mut tagged = pack_with(&registry, pack.text.clone());
    let mut today = tagged.settings.clone();
    today.biomes[i].tags = vec!["ns:high".to_owned()];
    tagged.merged = Ok(today);
    let world = open(&temp.0, &default_seed(1), &tagged, &registry).unwrap();
    assert_eq!(world.worldgen, pack.settings);
    assert!(world.biomes_today.biomes[i].is_named("#ns:high"));
    drop(world);
    // Packs whose lands do not merge open a world made before: the game's own land tells.
    tagged.merged = Err("two packs say one thing".to_owned());
    let world = open(&temp.0, &default_seed(1), &tagged, &registry).unwrap();
    assert!(!world.biomes_today.biomes[i].is_named("#ns:high"));
}

/// The generator lays fluid at rest under the rule the world was made with: a pack that changes
/// it changes how fluid flows, never the chunks still to come.
#[test]
fn a_pack_that_changes_how_a_fluid_spreads_does_not_change_an_existing_world() {
    let temp = TempDir::new("world", "spread");
    let (registry, pack) = shipped_content();
    let made = open(&temp.0, &default_seed(1), &pack, &registry).unwrap();
    assert!(!made.meta.fluid_spread.is_empty());
    drop(made);
    let mut tuned = pack.clone();
    for rule in tuned.rules.fluids.values_mut() {
        rule.spread.drop_off = 5;
        rule.spread.renewable = None;
        rule.spread.delay_ms = 7;
    }
    let world = open(&temp.0, &default_seed(1), &tuned, &registry).unwrap();
    let read = world.meta.fluids_as_made(world.rules.fluids.clone());
    for (name, rule) in &read {
        let (then, now) = (&pack.rules.fluids[name].spread, &rule.spread);
        assert_eq!(
            (now.drop_off, now.renewable),
            (then.drop_off, then.renewable)
        );
        // What the generator does not read follows the pack.
        assert_eq!(now.delay_ms, 7);
    }
    // The server's flow follows the pack.
    assert_eq!(world.rules.fluids, tuned.rules.fluids);
}

#[test]
fn an_edited_fluid_spread_is_detected() {
    let temp = TempDir::new("world", "spread_edited");
    let (registry, pack) = shipped_content();
    drop(open(&temp.0, &default_seed(1), &pack, &registry).unwrap());
    let path = world_file(&temp.0);
    let text = fs::read_to_string(&path).unwrap();
    let edited = text.replacen("drop_off:", "drop_off: 1", 1);
    assert_ne!(edited, text);
    fs::write(&path, edited).unwrap();
    let found = mismatches(open(&temp.0, &default_seed(1), &pack, &registry));
    assert!(
        matches!(found.as_slice(), [Mismatch::SnapshotHash { .. }]),
        "{found:?}"
    );
}

#[test]
fn every_mismatch_is_listed() {
    let temp = TempDir::new("world", "mismatch");
    let (registry, pack) = shipped_content();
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
        [Mismatch::Seed {
            world: 1,
            requested: 2,
            origin: ConfigOrigin::Env { name: env::SEED },
        },]
    );
    for expected in [
        NAME,
        "seed",
        "not this world's seed",
        "env VOXEL_SEED asks for 2",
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
    let temp = TempDir::new("world", "algorithm");
    let (registry, pack) = shipped_content();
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
    let temp = TempDir::new("world", "snapshot");
    let (registry, pack) = shipped_content();
    drop(open(&temp.0, &default_seed(1), &pack, &registry).unwrap());
    let path = world_file(&temp.0);
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, text.replacen("sea_level: 0,", "sea_level: 1,", 1)).unwrap();
    let found = mismatches(open(&temp.0, &default_seed(1), &pack, &registry));
    assert!(
        matches!(found.as_slice(), [Mismatch::SnapshotHash { .. }]),
        "{found:?}"
    );
}

#[test]
fn another_format_version_is_refused_by_its_version() {
    let temp = TempDir::new("world", "format");
    let (registry, pack) = shipped_content();
    fs::create_dir_all(temp.0.join(NAME)).unwrap();
    fs::write(world_file(&temp.0), "(version: 4, regions: [(1, 2)])").unwrap();
    let result = open(&temp.0, &default_seed(1), &pack, &registry);
    assert_eq!(mismatches(result), [Mismatch::FormatVersion { found: 4 }]);
}

#[test]
fn an_invalid_world_file_is_refused_with_its_position() {
    let temp = TempDir::new("world", "invalid");
    let (registry, pack) = shipped_content();
    fs::create_dir_all(temp.0.join(NAME)).unwrap();
    fs::write(world_file(&temp.0), "(\n    version: 3,\n    bogus: 3,\n)").unwrap();
    let error = open(&temp.0, &default_seed(1), &pack, &registry).unwrap_err();
    assert!(
        matches!(error, WorldFolderError::Unreadable(_)),
        "{error:?}"
    );
    let message = error.to_string();
    assert!(message.contains("world.ron:3:"), "{message}");
    assert!(message.contains("bogus"), "{message}");
}

/// A program started at that instant holds a copy of every open file until it runs its own code
/// (`fork`, then `exec`), and closing ours alone would leave the world locked by the copy: a
/// world left and played again at once was refused (seen in the tests that start programs).
#[test]
fn a_released_world_is_free_whatever_copy_of_its_lock_is_left() {
    let temp = TempDir::new("world", "lock_copy");
    let first = lock(&temp.0, NAME).unwrap();
    let _copy = first.file.try_clone().unwrap();
    assert!(matches!(
        lock(&temp.0, NAME),
        Err(WorldFolderError::Locked { .. })
    ));
    drop(first);
    lock(&temp.0, NAME).unwrap();
}

#[test]
fn a_locked_world_does_not_open_twice() {
    let temp = TempDir::new("world", "lock");
    let (registry, pack) = shipped_content();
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
    let temp = TempDir::new("world", "atomic");
    let (registry, pack) = shipped_content();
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
    let temp = TempDir::new("world", "foreign");
    let (registry, pack) = shipped_content();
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
    let temp = TempDir::new("world", "name");
    let (registry, pack) = shipped_content();
    let result = open_or_create(&WorldRequest {
        worlds_dir: &temp.0,
        name: "../escape",
        display_name: None,
        existing_only: false,
        seed: &default_seed(1),
        allow_cheats: &Sourced::new(false, ConfigOrigin::Default),
        on_death: &Sourced::new(None, ConfigOrigin::Default),
        mode: &Sourced::new(None, ConfigOrigin::Default),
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
    let meta = WorldMeta::new(
        "w",
        u64::MAX,
        true,
        "survival",
        snapshot,
        &[],
        NOW.to_owned(),
    );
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

/// ADR 0031: "allow cheats" is chosen at creation, written in `world.ron` and
/// kept: a default (unset) request never changes it.
#[test]
fn allow_cheats_is_written_at_creation_and_kept() {
    let temp = TempDir::new("world", "cheats-kept");
    let (registry, pack) = shipped_content();
    let allowed = Sourced::new(true, ConfigOrigin::Default);
    let created = open_with_cheats(&temp.0, &default_seed(1), &allowed, &pack, &registry).unwrap();
    assert!(created.created);
    assert!(created.meta.allow_cheats);
    assert_eq!(created.meta.version, WORLD_FORMAT_VERSION);
    drop(created);
    let text = fs::read_to_string(world_file(&temp.0)).unwrap();
    assert!(text.contains("allow_cheats: true"), "{text}");
    // The default `false` is not a request: the world keeps its own.
    let reopened = open(&temp.0, &default_seed(1), &pack, &registry).unwrap();
    assert!(reopened.meta.allow_cheats);
}

/// A value set by the configuration that differs from the world's refuses it, naming both;
/// the same value set opens it.
#[test]
fn a_set_allow_cheats_that_differs_refuses_the_world() {
    let temp = TempDir::new("world", "cheats-differs");
    let (registry, pack) = shipped_content();
    drop(open(&temp.0, &default_seed(1), &pack, &registry).unwrap());
    let origin = ConfigOrigin::file("server.ron");
    let asked = Sourced::new(true, origin.clone());
    let result = open_with_cheats(&temp.0, &default_seed(1), &asked, &pack, &registry);
    assert_eq!(
        mismatches(result),
        [Mismatch::Cheats {
            world: false,
            requested: true,
            origin: origin.clone(),
        }]
    );
    let same = Sourced::new(false, origin);
    let world = open_with_cheats(&temp.0, &default_seed(1), &same, &pack, &registry).unwrap();
    assert!(!world.meta.allow_cheats);
}

/// ADR 0091: a new world has what its pack proposes, or what is asked for; it keeps it, and one made
/// before the setting leaves the stacks with who dies.
#[test]
fn what_becomes_of_the_stacks_of_the_dead_is_chosen_once() {
    let temp = TempDir::new("world", "on-death");
    let (registry, pack) = shipped_content();
    let open = |name, on_death: &Sourced<Option<OnDeath>>| {
        open_or_create(&WorldRequest {
            worlds_dir: &temp.0,
            name,
            display_name: None,
            existing_only: false,
            seed: &default_seed(1),
            allow_cheats: &Sourced::new(false, ConfigOrigin::Default),
            on_death,
            mode: &Sourced::new(None, ConfigOrigin::Default),
            pack: &pack,
            registry: &registry,
            now_utc: NOW.to_owned(),
        })
    };
    assert_eq!(pack.on_death, OnDeath::Drop);
    let unasked = Sourced::new(None, ConfigOrigin::Default);
    assert_eq!(open("one", &unasked).unwrap().meta.on_death, OnDeath::Drop);
    let origin = ConfigOrigin::file("server.ron");
    let keep = Sourced::new(Some(OnDeath::Keep), origin.clone());
    assert_eq!(open("two", &keep).unwrap().meta.on_death, OnDeath::Keep);
    assert_eq!(open("two", &unasked).unwrap().meta.on_death, OnDeath::Keep);
    assert_eq!(
        mismatches(open("one", &keep)),
        [Mismatch::OnDeath {
            world: OnDeath::Drop,
            requested: OnDeath::Keep,
            origin,
        }]
    );

    let path = temp.0.join("one").join(WORLD_FILE);
    let text = fs::read_to_string(&path).unwrap();
    let before: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim_start().starts_with("on_death:"))
        .collect();
    assert!(before.len() < text.lines().count(), "{text}");
    fs::write(&path, before.join("\n")).unwrap();
    assert_eq!(open("one", &unasked).unwrap().meta.on_death, OnDeath::Keep);
}

/// ADR 0099: as above; and one made before the setting plays as it did, blocks free where cheats were allowed.
#[test]
fn the_mode_players_start_in_is_chosen_once() {
    let temp = TempDir::new("world", "mode");
    let (registry, mut pack) = shipped_content();
    pack.content.modes = modes();
    let open = |name, cheats, mode: Option<&str>, origin| {
        open_or_create(&WorldRequest {
            worlds_dir: &temp.0,
            name,
            display_name: None,
            existing_only: false,
            seed: &default_seed(1),
            allow_cheats: &Sourced::new(cheats, ConfigOrigin::Default),
            on_death: &Sourced::new(None, ConfigOrigin::Default),
            mode: &Sourced::new(mode.map(str::to_owned), origin),
            pack: &pack,
            registry: &registry,
            now_utc: NOW.to_owned(),
        })
    };
    let unset = ConfigOrigin::Default;
    let file = ConfigOrigin::file("server.ron");
    let first = open("one", true, None, unset.clone()).unwrap().meta;
    assert_eq!(first.mode.as_deref(), Some("a:plain"));
    assert_eq!(first.mode_among(&modes()), Some(1));
    // Its name alone is enough.
    let free = open("two", false, Some("free"), file.clone()).unwrap().meta;
    assert_eq!(free.mode.as_deref(), Some("a:free"));
    assert!(open("two", false, Some("a:free"), file.clone()).is_ok());
    assert_eq!(
        mismatches(open("two", false, Some("plain"), file.clone())),
        [Mismatch::Mode {
            world: Some("a:free".to_owned()),
            requested: "plain".to_owned(),
            origin: file.clone(),
        }]
    );
    let unknown = open("three", false, Some("b:free"), file);
    assert!(matches!(unknown, Err(WorldFolderError::NoSuchMode { .. })));
    assert!(!temp.0.join("three").exists());

    for (name, cheats, expected) in [("four", true, 0), ("five", false, 1)] {
        drop(open(name, cheats, None, unset.clone()).unwrap());
        let path = temp.0.join(name).join(WORLD_FILE);
        let text = fs::read_to_string(&path).unwrap();
        let before: Vec<&str> = text
            .lines()
            .filter(|line| !line.trim_start().starts_with("mode:"))
            .collect();
        assert!(before.len() < text.lines().count(), "{text}");
        fs::write(&path, before.join("\n")).unwrap();
        let meta = open(name, cheats, None, unset.clone()).unwrap().meta;
        assert_eq!(meta.mode, None);
        assert_eq!(meta.mode_among(&modes()), Some(expected));
    }
    // Its pack is gone.
    let gone = first.in_mode(Some("b:other".to_owned()));
    assert_eq!(gone.mode_among(&modes()), Some(0));
    assert_eq!(gone.mode_among(&ModeTable::default()), None);
}

/// The mode a world was made with is found under the name it has today, asked for or not, its file left as it was; so is one
/// whose pack was renamed as well.
#[test]
fn a_world_keeps_its_mode_when_it_is_renamed() {
    let temp = TempDir::new("world", "mode-renamed");
    let (registry, mut pack) = shipped_content();
    pack.content.modes = modes();
    let open = |pack: &PackWorldgen, mode: Option<&str>| {
        open_or_create(&WorldRequest {
            worlds_dir: &temp.0,
            name: NAME,
            display_name: None,
            existing_only: false,
            seed: &default_seed(1),
            allow_cheats: &Sourced::new(false, ConfigOrigin::Default),
            on_death: &Sourced::new(None, ConfigOrigin::Default),
            mode: &Sourced::new(mode.map(str::to_owned), ConfigOrigin::file("server.ron")),
            pack,
            registry: &registry,
            now_utc: NOW.to_owned(),
        })
    };
    drop(open(&pack, Some("a:free")).unwrap());
    let written = fs::read_to_string(world_file(&temp.0)).unwrap();

    for (today, short) in [("a:unbound", "unbound"), ("b:open", "open")] {
        let named = vec![
            ("a:plain".to_owned(), ModeRules::default()),
            (today.to_owned(), ModeRules::default()),
        ];
        pack.content.modes = ModeTable::new(named, Some(0)).unwrap();
        let renamed = [(NameKind::Mode, "a:free".to_owned(), today.to_owned())];
        pack.content.renames = renamed.into_iter().collect();
        // A setting that says the former name still is no other mode.
        for asked in [None, Some(short), Some("free"), Some("a:free")] {
            let meta = open(&pack, asked).unwrap().meta;
            assert_eq!(meta.mode.as_deref(), Some(today), "{asked:?}");
            assert_eq!(meta.mode_among(&pack.content.modes), Some(1));
        }
        assert!(open(&pack, Some("plain")).is_err());
    }
    assert_eq!(fs::read_to_string(world_file(&temp.0)).unwrap(), written);
}

/// ADR 0039: a world made before the engine/game split (`world.ron` format 1 or 2,
/// no `game_pack`) is refused by its own mismatch, which says to delete it, and is left as it
/// is; the list says the same.
#[test]
fn a_world_made_before_the_split_is_refused_and_left_alone() {
    let temp = TempDir::new("world", "before-split");
    let (registry, pack) = shipped_content();
    drop(open(&temp.0, &default_seed(5), &pack, &registry).unwrap());
    let path = world_file(&temp.0);
    let current = fs::read_to_string(&path).unwrap();
    for version in [1, 2] {
        let old: String = current
            .lines()
            .filter(|line| !line.trim_start().starts_with("game_pack:"))
            .map(|line| line.replace("version: 3,", &format!("version: {version},")))
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(&path, &old).unwrap();
        let found = mismatches(open(&temp.0, &default_seed(5), &pack, &registry));
        assert_eq!(found, [Mismatch::BeforeTheSplit { version }]);
        assert!(found[0].to_string().contains("delete it"), "{}", found[0]);
        assert_eq!(fs::read_to_string(&path).unwrap(), old, "never rewritten");
        let listed = read_meta(&temp.0.join(NAME)).unwrap_err();
        assert!(listed.contains("engine and game split"), "{listed}");
    }
}

/// A world made with another game pack than the one loaded is refused, naming both.
#[test]
fn a_world_of_another_game_is_refused() {
    let temp = TempDir::new("world", "other-game");
    let (registry, pack) = shipped_content();
    drop(open(&temp.0, &default_seed(5), &pack, &registry).unwrap());
    let other = PackWorldgen {
        pack: "creative".to_owned(),
        ..pack.clone()
    };
    let found = mismatches(open(&temp.0, &default_seed(5), &other, &registry));
    assert_eq!(
        found,
        [Mismatch::GamePack {
            world: game_content::test_support::GAME_PACK_ID.to_owned(),
            loaded: "creative".to_owned(),
        }]
    );
}

/// `pack` loaded for a world that chose `add_ons`, of which `absent` are not installed.
fn with_add_ons(pack: &PackWorldgen, add_ons: &[&str], absent: &[&str]) -> PackWorldgen {
    let set = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect();
    PackWorldgen {
        packs: WorldPacks {
            add_ons: set(add_ons),
            absent: set(absent),
            ..WorldPacks::default()
        },
        ..pack.clone()
    }
}

/// ADR 0072: a world records the add-on packs it was made with and says so before it is opened;
/// settings that ask for others are refused, naming both and the line to edit; the line edited
/// while the world is closed, it opens with the new packs, its land untouched.
#[test]
fn a_world_keeps_the_add_ons_it_was_made_with() {
    let temp = TempDir::new("world", "add-ons");
    let (registry, plain) = shipped_content();
    let lamps = with_add_ons(&plain, &["lamps"], &[]);
    let made = open(&temp.0, &default_seed(5), &lamps, &registry).unwrap();
    let land = made.worldgen.clone();
    drop(made);
    let dir = temp.0.join(NAME);
    let own = packs_of_world(&dir).unwrap().unwrap();
    assert_eq!(
        own.game.as_deref(),
        Some(game_content::test_support::GAME_PACK_ID)
    );
    assert_eq!(own.add_ons, lamps.packs.add_ons);
    drop(open(&temp.0, &default_seed(5), &lamps, &registry).unwrap());

    let found = mismatches(open(&temp.0, &default_seed(5), &plain, &registry));
    assert_eq!(
        found,
        [Mismatch::Packs {
            world: lamps.packs.add_ons.clone(),
            loaded: BTreeSet::new(),
        }]
    );
    let told = found[0].to_string();
    assert!(
        told.contains("`lamps`") && told.contains("world.ron"),
        "{told}"
    );

    let path = world_file(&temp.0);
    let text = fs::read_to_string(&path).unwrap();
    let line = text
        .lines()
        .find(|line| line.trim_start().starts_with("packs:"))
        .unwrap();
    fs::write(
        &path,
        text.replace(line, r#"    packs: ["wires", "lamps"],"#),
    )
    .unwrap();
    let both = with_add_ons(&plain, &["lamps", "wires"], &[]);
    assert_eq!(
        packs_of_world(&dir).unwrap().unwrap().add_ons,
        both.packs.add_ons
    );
    let edited = open(&temp.0, &default_seed(5), &both, &registry).unwrap();
    assert!(!edited.created);
    assert_eq!(edited.worldgen, land);
}

/// Review of ADR 0072: a world whose game and add-on were renamed since is the world of those
/// packs, its file left as it is. Failed before: refused as a world of other packs.
#[test]
fn a_world_opens_with_its_packs_renamed() {
    let temp = TempDir::new("world", "renamed-packs");
    let (registry, plain) = shipped_content();
    let made = with_add_ons(&plain, &["lamps"], &[]);
    drop(open(&temp.0, &default_seed(5), &made, &registry).unwrap());
    let before = fs::read_to_string(world_file(&temp.0)).unwrap();
    let renamed = |id: &str, former: &str| {
        game_content::pack::parse_manifest(&format!(
            r#"(id: "{id}", version: "1.0.0", api_version: 1, former_ids: ["{former}"])"#
        ))
        .unwrap()
    };
    let mut today = with_add_ons(&plain, &["lights"], &[]);
    today.pack = "homestead".to_owned();
    today.packs.former = FormerIds::of(&[
        renamed("homestead", game_content::test_support::GAME_PACK_ID),
        renamed("lights", "lamps"),
    ]);
    let world = open(&temp.0, &default_seed(5), &today, &registry).unwrap();
    assert_eq!(world.meta.game_pack, "homestead");
    assert_eq!(world.meta.packs, today.packs.add_ons);
    drop(world);
    assert_eq!(fs::read_to_string(world_file(&temp.0)).unwrap(), before);
}

/// A world made before ADR 0072 has no `packs` line: it plays with its game alone, as it did.
#[test]
fn a_world_without_a_packs_line_plays_with_its_game_alone() {
    let temp = TempDir::new("world", "no-packs-line");
    let (registry, plain) = shipped_content();
    drop(open(&temp.0, &default_seed(5), &plain, &registry).unwrap());
    let path = world_file(&temp.0);
    let text: String = fs::read_to_string(&path)
        .unwrap()
        .lines()
        .filter(|line| !line.trim_start().starts_with("packs:"))
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(&path, &text).unwrap();
    let world = open(&temp.0, &default_seed(5), &plain, &registry).unwrap();
    assert!(!world.created && world.meta.packs.is_empty());
    drop(world);
    assert_eq!(fs::read_to_string(&path).unwrap(), text, "never rewritten");
}

/// ADR 0072: a pack that is not installed makes no new world, and leaves nothing behind; a world
/// made with it opens, its blocks missing content for ADR 0037 to handle.
#[test]
fn a_pack_not_installed_refuses_only_a_new_world() {
    let temp = TempDir::new("world", "absent-pack");
    let (registry, plain) = shipped_content();
    let gone = with_add_ons(&plain, &["lamps"], &["lamps"]);
    let error = open(&temp.0, &default_seed(5), &gone, &registry).unwrap_err();
    assert!(
        matches!(error, WorldFolderError::PacksAbsent { .. }),
        "{error:?}"
    );
    assert!(error.to_string().contains("`lamps`"), "{error}");
    assert!(!temp.0.join(NAME).exists(), "not even a folder");

    let installed = with_add_ons(&plain, &["lamps"], &[]);
    drop(open(&temp.0, &default_seed(5), &installed, &registry).unwrap());
    let world = open(&temp.0, &default_seed(5), &gone, &registry).unwrap();
    assert!(!world.created);
}

/// A file must say whether it allows cheats: a missing `allow_cheats` is refused
/// with its position, never read as either.
#[test]
fn a_world_without_allow_cheats_is_refused() {
    let temp = TempDir::new("world", "cheats-missing");
    let (registry, pack) = shipped_content();
    drop(open(&temp.0, &default_seed(5), &pack, &registry).unwrap());
    let path = world_file(&temp.0);
    let text: String = fs::read_to_string(&path)
        .unwrap()
        .lines()
        .filter(|line| !line.trim_start().starts_with("allow_cheats:"))
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(&path, text).unwrap();
    let error = open(&temp.0, &default_seed(5), &pack, &registry).unwrap_err();
    assert!(
        matches!(error, WorldFolderError::Unreadable(_)),
        "{error:?}"
    );
    assert!(error.to_string().contains("allow_cheats"), "{error}");
}

/// A mod's fragment: a placement of its own on the plains.
const FRAGMENT: &str = r#"(
    programs: { "mymod:stub": [["uu"]] },
    kinds: [
        (name: "mymod:stub", programs: "mymod:stub", stem: "mossholm_survival:oak_branch", taper: 1, limb_radius: 7),
    ],
    placements: [
        (
            biome: "core:plains",
            salt: "mymod:plains_stubs",
            cell: 16,
            spread: 4,
            chance: 0.2,
            groves: None,
            max_slope: 2,
            ground: ["mossholm_survival:grass_block"],
            kinds: [(kind: "mymod:stub", weight: 1)],
        ),
    ],
)"#;

/// `pack` with the mod's fragment installed.
fn with_fragment(pack: &PackWorldgen, registry: &BlockRegistry, text: &str) -> PackWorldgen {
    let fragments = vec![crate::world::WorldgenFragmentText {
        pack: "mymod".to_owned(),
        file: "mymod/world/worldgen/stubs.ron".to_owned(),
        text: text.to_owned(),
    }];
    let sources: Vec<game_content::worldgen::FragmentSource<'_>> = fragments
        .iter()
        .map(|f| game_content::worldgen::FragmentSource {
            pack: &f.pack,
            file: &f.file,
            text: &f.text,
        })
        .collect();
    let merged = game_content::worldgen::merge_worldgen(&pack.settings, &sources, registry)
        .map_err(|e| e.to_string());
    PackWorldgen {
        fragments: fragments.clone(),
        merged,
        ..pack.clone()
    }
}

fn has_stubs(world: &OpenedWorld) -> bool {
    world
        .worldgen
        .features
        .placements
        .iter()
        .any(|p| p.salt == "mymod:plains_stubs")
}

/// A world made with a mod's fragment keeps it in its `world.ron` and
/// generates with it, even once the mod is gone; a world made without it never takes a mod
/// installed later; an edit of the kept fragment is detected.
#[test]
fn a_world_keeps_the_fragments_it_was_made_with() {
    let (registry, pack) = shipped_content();
    let modded = with_fragment(&pack, &registry, FRAGMENT);

    let temp = TempDir::new("world", "fragments-kept");
    let made = open(&temp.0, &default_seed(3), &modded, &registry).unwrap();
    assert!(made.created && has_stubs(&made));
    assert_eq!(made.meta.worldgen_fragments, modded.fragments);
    drop(made);
    // The mod removed: the world still generates with it.
    let reopened = open(&temp.0, &default_seed(3), &pack, &registry).unwrap();
    assert!(!reopened.created && has_stubs(&reopened));
    drop(reopened);
    // Its kept fragment edited by hand: the hash says so.
    let path = world_file(&temp.0);
    let text = fs::read_to_string(&path).unwrap();
    assert_eq!(text.matches("mymod:plains_stubs").count(), 1);
    fs::write(
        &path,
        text.replacen("mymod:plains_stubs", "mymod:plains_stubz", 1),
    )
    .unwrap();
    let found = mismatches(open(&temp.0, &default_seed(3), &pack, &registry));
    assert!(
        matches!(found.as_slice(), [Mismatch::SnapshotHash { .. }]),
        "{found:?}"
    );

    let temp = TempDir::new("world", "fragments-later");
    let plain = open(&temp.0, &default_seed(3), &pack, &registry).unwrap();
    assert!(!has_stubs(&plain) && plain.meta.worldgen_fragments.is_empty());
    drop(plain);
    // The mod installed later: this world ignores it.
    let later = open(&temp.0, &default_seed(3), &modded, &registry).unwrap();
    assert!(!has_stubs(&later));
}

/// Review of F7b: fragments that do not merge (a later mod's typo or a conflict) never keep an
/// existing world from opening; only a new world is refused, saying why.
#[test]
fn packs_fragments_that_do_not_merge_refuse_only_a_new_world() {
    let (registry, pack) = shipped_content();
    let broken = with_fragment(&pack, &registry, "(kinds: [)");
    assert!(broken.merged.is_err());
    let temp = TempDir::new("world", "fragments-broken");
    drop(open(&temp.0, &default_seed(3), &pack, &registry).unwrap());
    assert!(open(&temp.0, &default_seed(3), &broken, &registry).is_ok());
    let fresh = TempDir::new("world", "fragments-broken-new");
    let error = open(&fresh.0, &default_seed(3), &broken, &registry).unwrap_err();
    assert!(
        matches!(
            error,
            WorldFolderError::NoLand(Mismatch::PackFragments { .. })
        ),
        "{error:?}"
    );
    assert!(!fresh.0.join(NAME).exists(), "not even a folder");
}

/// A land past the world's height is refused before anything is written, never
/// after, which left a world that could not open.
#[test]
fn a_land_past_the_worlds_height_writes_no_world() {
    let (registry, mut pack) = shipped_content();
    let settings = pack.merged.as_mut().unwrap();
    settings.shape.height.value = game_content::worldgen::FieldNode::Const(500.0);
    settings.shape.height.range = (-512.0, 512.0);
    let temp = TempDir::new("world", "land-too-high");
    let error = open(&temp.0, &default_seed(3), &pack, &registry).unwrap_err();
    assert!(
        matches!(
            error,
            WorldFolderError::NoLand(Mismatch::PackWorldgen { .. })
        ),
        "{error:?}"
    );
    assert!(!temp.0.join(NAME).exists(), "not even a folder");
}

/// Review of F7b: a world whose own fragments name a block its content no longer has is
/// refused naming the packs to install again (here the fragment's ground, which the base
/// settings never name).
#[test]
fn a_world_whose_fragments_no_longer_load_names_their_packs() {
    let (registry, pack) = shipped_content();
    let modded = with_fragment(
        &pack,
        &registry,
        &FRAGMENT.replace(
            "ground: [\"mossholm_survival:grass_block\"]",
            "ground: [\"mossholm_survival:amethyst_block\"]",
        ),
    );
    assert!(modded.merged.is_ok());
    let base = include_str!("../../../../../content/mossholm_survival/world/worldgen.ron");
    assert!(!base.contains("amethyst_block"), "take another one");
    let temp = TempDir::new("world", "fragments-gone");
    drop(open(&temp.0, &default_seed(3), &modded, &registry).unwrap());
    let files: Vec<(&str, &str)> = game_content::test_support::GAME_BLOCK_FILES
        .iter()
        .copied()
        .filter(|(name, _)| *name != "amethyst_block.ron")
        .collect();
    let without = game_content::test_support::shipped_with(&files)
        .unwrap()
        .registry;
    let found = mismatches(open(&temp.0, &default_seed(3), &pack, &without));
    assert!(
        matches!(
            found.as_slice(),
            [Mismatch::WorldFragments { packs, .. }] if packs == &["mymod".to_owned()]
        ),
        "{found:?}"
    );
}

/// Failed before: the settings of a new world were given up at the first refusal of
/// their file by another program. The elapsed time is a lower bound of the waits between the
/// attempts.
#[cfg(windows)]
#[test]
fn a_settings_file_held_by_another_program_is_waited_for() {
    let temp = TempDir::new("folder", "held-file");
    write_atomic(&temp.0, "first").unwrap();
    let path = temp.0.join(WORLD_FILE);
    let holder = crate::test_support::hold_against_removal(&path);
    let started = std::time::Instant::now();
    assert!(write_atomic(&temp.0, "second").is_err());
    let waited = started.elapsed();
    assert!(waited.as_millis() >= 500, "gave up after {waited:?}");
    drop(holder);
    write_atomic(&temp.0, "second").unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "second");
}
