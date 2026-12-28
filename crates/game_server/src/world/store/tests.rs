//! The world store on a real file system, a temporary worlds folder per test.

use std::fs;

use game_persistence::kill_harness::{ChildEnd, child_parameters, park_at, run_and_kill};
use proptest::prelude::*;

use super::*;
use crate::test_support::{TempDir, shipped_content};
use crate::world::folder::{
    OpenedWorld, SETTINGS_RENAMED, SETTINGS_WRITTEN, WorldMeta, open_or_create,
};

pub(super) fn new_world<'a>(
    dir: &'a Path,
    name: &'a str,
    seed: Option<u64>,
    content: &'a (BlockRegistry, PackWorldgen),
) -> NewWorld<'a> {
    NewWorld {
        worlds_dir: dir,
        name,
        seed,
        allow_cheats: false,
        on_death: None,
        mode: None,
        registry: &content.0,
        pack: &content.1,
    }
}

fn meta(dir: &Path, id: &str) -> WorldMeta {
    folder::read_meta(&dir.join(id)).unwrap()
}

#[test]
fn a_created_world_keeps_its_display_name_and_seed_and_opens_as_a_server_world() {
    let temp = TempDir::new("store", "create");
    let content = shipped_content();
    let id = create(&new_world(&temp.0, "  Mon Monde Été  ", Some(42), &content)).unwrap();
    assert_eq!(id, "mon-monde-ete");
    let meta = meta(&temp.0, &id);
    assert_eq!(meta.name, "Mon Monde Été");
    assert_eq!(meta.seed, 42);
    // Released: the server path opens it (not created again), with its seed.
    let opened = open_or_create(&WorldRequest {
        worlds_dir: &temp.0,
        name: &id,
        display_name: None,
        existing_only: false,
        seed: &Sourced::new(1, ConfigOrigin::Default),
        allow_cheats: &Sourced::new(false, ConfigOrigin::Default),
        on_death: &Sourced::new(None, ConfigOrigin::Default),
        mode: &Sourced::new(None, ConfigOrigin::Default),
        pack: &content.1,
        registry: &content.0,
        now_utc: folder::utc_now(),
    })
    .unwrap();
    assert!(!opened.created);
    assert_eq!(opened.meta.seed, 42);
}

#[test]
fn two_worlds_of_one_name_get_two_folders_and_no_seed_is_random() {
    let temp = TempDir::new("store", "twice");
    let content = shipped_content();
    let first = create(&new_world(&temp.0, "My World", None, &content)).unwrap();
    let second = create(&new_world(&temp.0, "My World", None, &content)).unwrap();
    assert_eq!(
        (first.as_str(), second.as_str()),
        ("my-world", "my-world-2")
    );
    assert_ne!(meta(&temp.0, &first).seed, meta(&temp.0, &second).seed);
}

#[test]
fn an_invalid_name_creates_nothing() {
    let temp = TempDir::new("store", "invalid");
    let content = shipped_content();
    let too_long = "x".repeat(MAX_DISPLAY_NAME_CHARS + 1);
    for name in [
        "",
        "   ",
        "a\nb",
        "a\u{2028}b",
        "\u{202E}dlrow",
        "\u{200B}",
        "\u{200B}\u{200B} ",
        too_long.as_str(),
    ] {
        let error = create(&new_world(&temp.0, name, Some(1), &content)).unwrap_err();
        assert!(
            matches!(error, StoreError::InvalidName(_)),
            "{name:?}: {error}"
        );
    }
    // Not even an empty folder.
    assert!(!temp.0.exists() || fs::read_dir(&temp.0).unwrap().next().is_none());
}

/// A deletion stopped half way (a file another program had open) leaves the marker: the
/// folder lists as partly deleted, no server opens it (never a world regenerated over part of
/// its data), and deleting it again finishes.
#[test]
fn a_partly_deleted_world_lists_as_such_opens_nowhere_and_deletes_again() {
    let temp = TempDir::new("store", "partly");
    let content = shipped_content();
    let id = create(&new_world(&temp.0, "Half", Some(5), &content)).unwrap();
    let dir = temp.0.join(&id);
    fs::write(dir.join(DATABASE_FILE), b"data").unwrap();
    // What `delete` leaves when removing world.sqlite fails.
    fs::rename(dir.join(WORLD_FILE), dir.join(DELETING_FILE)).unwrap();

    let worlds = list(&temp.0).unwrap();
    assert_eq!(worlds.len(), 1);
    assert_eq!(worlds[0].status, WorldStatus::PartlyDeleted);
    let opened = open_or_create(&WorldRequest {
        worlds_dir: &temp.0,
        name: &id,
        display_name: None,
        existing_only: false,
        seed: &Sourced::new(5, ConfigOrigin::Default),
        allow_cheats: &Sourced::new(false, ConfigOrigin::Default),
        on_death: &Sourced::new(None, ConfigOrigin::Default),
        mode: &Sourced::new(None, ConfigOrigin::Default),
        pack: &content.1,
        registry: &content.0,
        now_utc: folder::utc_now(),
    });
    assert!(
        matches!(opened, Err(WorldFolderError::NotAWorld { .. })),
        "{opened:?}"
    );

    delete(&temp.0, &id).unwrap();
    assert!(!dir.exists());
}

/// A world folder that is a link (moved to another disk) is never emptied through the link.
#[cfg(unix)]
#[test]
fn delete_refuses_a_world_folder_that_is_a_link() {
    let temp = TempDir::new("store", "link");
    let content = shipped_content();
    let id = create(&new_world(&temp.0, "Real", Some(6), &content)).unwrap();
    std::os::unix::fs::symlink(temp.0.join(&id), temp.0.join("alias")).unwrap();
    let error = delete(&temp.0, "alias").unwrap_err();
    assert!(matches!(error, StoreError::Link(_)), "{error}");
    assert!(temp.0.join(&id).join(WORLD_FILE).exists());
}

#[test]
fn the_list_shows_names_and_status_most_recently_played_first() {
    let temp = TempDir::new("store", "list");
    let content = shipped_content();
    assert!(list(&temp.0.join("missing")).unwrap().is_empty());
    let older = create(&new_world(&temp.0, "Older", Some(1), &content)).unwrap();
    let newer = create(&new_world(&temp.0, "Newer", Some(2), &content)).unwrap();
    // Unreadable: a broken world.ron.
    fs::create_dir(temp.0.join("broken")).unwrap();
    fs::write(temp.0.join("broken").join(WORLD_FILE), b"(version: 9)").unwrap();
    // Played: its database is newer than every world.ron.
    std::thread::sleep(std::time::Duration::from_millis(20));
    fs::write(temp.0.join(&newer).join(DATABASE_FILE), b"").unwrap();
    // Its picture is told by its size, never read here.
    fs::write(temp.0.join(&newer).join(preview::PREVIEW_FILE), b"no png").unwrap();
    // Not worlds: a stray file, a folder without world.ron, a name no server opens.
    fs::write(temp.0.join("notes.txt"), b"").unwrap();
    fs::create_dir(temp.0.join("empty")).unwrap();
    fs::create_dir(temp.0.join("Bad Name")).unwrap();
    fs::write(temp.0.join("Bad Name").join(WORLD_FILE), b"").unwrap();
    let held = folder::lock(&temp.0.join(&older), &older).unwrap();

    let worlds = list(&temp.0).unwrap();
    let ids: Vec<&str> = worlds.iter().map(|w| w.id.as_str()).collect();
    assert_eq!(ids[0], newer, "{ids:?}");
    assert_eq!(ids.len(), 3, "{ids:?}");
    let by_id = |id: &str| worlds.iter().find(|w| w.id == id).unwrap();
    assert_eq!(by_id(&newer).name, "Newer");
    assert_eq!(by_id(&newer).preview.map(|stamp| stamp.bytes), Some(6));
    assert_eq!(by_id(&older).preview, None, "made before there were any");
    assert_eq!(by_id(&newer).status, WorldStatus::Ready);
    assert_eq!(by_id(&older).status, WorldStatus::Locked);
    assert!(matches!(by_id("broken").status, WorldStatus::Unreadable(_)));
    assert_eq!(by_id("broken").name, "broken");
    drop(held);
    assert_eq!(
        list(&temp.0)
            .unwrap()
            .into_iter()
            .find(|w| w.id == older)
            .unwrap()
            .status,
        WorldStatus::Ready,
        "listing never keeps a lock"
    );
}

/// A world another version of the generator made is listed with the reason, before anyone tries
/// to play it. Failed before: it was listed ready, and refused once opened.
#[test]
fn a_world_of_another_generator_version_is_listed_with_the_reason() {
    let temp = TempDir::new("store", "generator");
    let content = shipped_content();
    let id = create(&new_world(&temp.0, "Old Land", Some(1), &content)).unwrap();
    let path = temp.0.join(&id).join(WORLD_FILE);
    let text = fs::read_to_string(&path).unwrap();
    let edited = text.replacen(
        &format!("worldgen_algorithm: {},", game_worldgen::GENERATOR_VERSION),
        "worldgen_algorithm: 999,",
        1,
    );
    assert_ne!(edited, text);
    fs::write(&path, edited).unwrap();

    let listed = || list(&temp.0).unwrap().remove(0);
    let world = listed();
    assert_eq!(world.name, "Old Land", "its name is still shown");
    let WorldStatus::Unreadable(reason) = &world.status else {
        panic!("{:?}", world.status);
    };
    assert!(reason.contains("version 999"), "{reason}");
    // Held by the other build, it is not deletable: that is said first.
    let held = folder::lock(&temp.0.join(&id), &id).unwrap();
    assert_eq!(listed().status, WorldStatus::Locked);
    drop(held);
    delete(&temp.0, &id).unwrap();
}

#[test]
fn a_server_made_world_is_listed_under_its_folder_name() {
    let temp = TempDir::new("store", "server");
    let content = shipped_content();
    open_or_create(&WorldRequest {
        worlds_dir: &temp.0,
        name: "default",
        display_name: None,
        existing_only: false,
        seed: &Sourced::new(7, ConfigOrigin::Default),
        allow_cheats: &Sourced::new(false, ConfigOrigin::Default),
        on_death: &Sourced::new(None, ConfigOrigin::Default),
        mode: &Sourced::new(None, ConfigOrigin::Default),
        pack: &content.1,
        registry: &content.0,
        now_utc: folder::utc_now(),
    })
    .unwrap();
    let worlds = list(&temp.0).unwrap();
    assert_eq!(worlds.len(), 1);
    assert_eq!(
        (worlds[0].id.as_str(), worlds[0].name.as_str()),
        ("default", "default")
    );
}

#[test]
fn delete_refuses_a_held_world_and_foreign_folders_then_removes_a_free_one() {
    let temp = TempDir::new("store", "delete");
    let content = shipped_content();
    let id = create(&new_world(&temp.0, "Doomed", Some(3), &content)).unwrap();
    fs::write(temp.0.join(&id).join(DATABASE_FILE), b"data").unwrap();
    let held = folder::lock(&temp.0.join(&id), &id).unwrap();
    let error = delete(&temp.0, &id).unwrap_err();
    assert!(
        matches!(error, StoreError::Folder(WorldFolderError::Locked { .. })),
        "{error}"
    );
    assert!(
        temp.0.join(&id).join(DATABASE_FILE).exists(),
        "nothing deleted"
    );
    drop(held);

    fs::create_dir(temp.0.join("mine")).unwrap();
    fs::write(temp.0.join("mine").join("photo.png"), b"").unwrap();
    assert!(matches!(
        delete(&temp.0, "mine").unwrap_err(),
        StoreError::NotFound(_)
    ));
    assert!(temp.0.join("mine").join("photo.png").exists());
    assert!(matches!(
        delete(&temp.0, "../mine").unwrap_err(),
        StoreError::InvalidName(_)
    ));

    delete(&temp.0, &id).unwrap();
    assert!(!temp.0.join(&id).exists());
    assert!(list(&temp.0).unwrap().is_empty());
}

/// Opens world `id` as a server's start with seed 42 does (made when the folder holds none).
pub(super) fn start(
    dir: &Path,
    id: &str,
    content: &(BlockRegistry, PackWorldgen),
) -> Result<OpenedWorld, WorldFolderError> {
    open_or_create(&WorldRequest {
        worlds_dir: dir,
        name: id,
        display_name: None,
        existing_only: false,
        seed: &Sourced::new(42, ConfigOrigin::Default),
        allow_cheats: &Sourced::new(false, ConfigOrigin::Default),
        on_death: &Sourced::new(None, ConfigOrigin::Default),
        mode: &Sourced::new(None, ConfigOrigin::Default),
        pack: &content.1,
        registry: &content.0,
        now_utc: folder::utc_now(),
    })
}

/// The child: makes, deletes, copies or renames the world `killed` of a worlds folder, parked at a pass of a kill
/// point.
#[test]
#[ignore = "the child process of the world store's kill tests, started by them"]
fn store_child() {
    let Some(parameters) = child_parameters() else {
        return;
    };
    let mut parameters = parameters.splitn(4, ' ');
    let mut next = || parameters.next().unwrap();
    let (action, point, pass, dir) = (next(), next(), next(), Path::new(next()));
    assert!(park_at(point.to_owned(), pass.parse().unwrap()));
    match action {
        "create" => {
            let content = shipped_content();
            create(&new_world(dir, "Killed", Some(42), &content)).unwrap();
        }
        "delete" => delete(dir, "killed").unwrap(),
        "copy" => drop(copy(dir, "killed").unwrap()),
        "rename" => rename(dir, "killed", "Other").unwrap(),
        other => panic!("{other}: not an action"),
    }
}

/// Runs [`store_child`] on `dir` until the `pass`-th pass of `point`.
pub(super) fn kill_store(action: &str, point: &str, pass: u32, dir: &Path) -> ChildEnd {
    run_and_kill(
        "world::store::tests::store_child",
        &format!("{action} {point} {pass} {}", dir.display()),
    )
    .unwrap()
}

/// The game killed while it makes a world: the list shows the whole world or nothing, the name
/// can be used again, and a server started on the folder finds or makes the world asked for.
#[test]
fn a_kill_during_a_creation_leaves_a_whole_world_or_none() {
    let content = shipped_content();
    for point in [CLAIMED, SETTINGS_WRITTEN, SETTINGS_RENAMED] {
        let temp = TempDir::new("store", "kill-create");
        assert_eq!(
            kill_store("create", point, 1, &temp.0),
            ChildEnd::Killed,
            "{point}"
        );
        let made = point == SETTINGS_RENAMED;
        let worlds = list(&temp.0).unwrap();
        assert_eq!(worlds.len(), usize::from(made), "{point}: {worlds:?}");
        assert!(
            worlds
                .iter()
                .all(|world| world.name == "Killed" && world.status == WorldStatus::Ready)
        );

        // The folder left is not used again by the menu.
        let again = create(&new_world(&temp.0, "Killed", Some(1), &content)).unwrap();
        assert_eq!(again, "killed-2", "{point}");
        let opened = start(&temp.0, "killed", &content).unwrap();
        assert_eq!((opened.created, opened.meta.seed), (!made, 42), "{point}");
    }
}

/// The game killed while it deletes a world, after each of its steps: the world opens nowhere
/// while any of its data is left, and deleting it again finishes.
#[test]
fn a_kill_during_a_deletion_never_leaves_a_world_that_opens() {
    let content = shipped_content();
    for point in [MARKED, ENTRY_REMOVED, MARKER_REMOVED, LOCK_REMOVED] {
        let mut kills = 0;
        loop {
            let temp = TempDir::new("store", "kill-delete");
            let id = create(&new_world(&temp.0, "Killed", Some(42), &content)).unwrap();
            let dir = temp.0.join(&id);
            for file in [DATABASE_FILE, "world.sqlite-wal"] {
                fs::write(dir.join(file), b"data").unwrap();
            }
            let backup = dir.join("backups").join("old");
            fs::create_dir_all(&backup).unwrap();
            fs::write(backup.join(DATABASE_FILE), b"data").unwrap();

            if kill_store("delete", point, kills + 1, &temp.0) == ChildEnd::Finished {
                assert!(!dir.exists(), "{point}: the deletion ended");
                break;
            }
            kills += 1;
            let what = format!("{point}, pass {kills}");
            let worlds = list(&temp.0).unwrap();
            if dir.join(DELETING_FILE).exists() {
                assert_eq!(worlds.len(), 1, "{what}");
                assert_eq!(worlds[0].status, WorldStatus::PartlyDeleted, "{what}");
                let opened = start(&temp.0, &id, &content);
                assert!(
                    matches!(opened, Err(WorldFolderError::NotAWorld { .. })),
                    "{what}: {opened:?}"
                );
                delete(&temp.0, &id).unwrap();
                assert!(!dir.exists(), "{what}");
            } else {
                // Past the marker, nothing of the world is left: a start makes a new one.
                assert!(worlds.is_empty(), "{what}: {worlds:?}");
                let left: Vec<_> = fs::read_dir(&dir)
                    .unwrap()
                    .map(|entry| entry.unwrap().file_name())
                    .filter(|name| name != LOCK_FILE)
                    .collect();
                assert!(left.is_empty(), "{what}: {left:?}");
                assert!(start(&temp.0, &id, &content).unwrap().created, "{what}");
            }
        }
        // The two database files and the backups' folder.
        let expected = if point == ENTRY_REMOVED { 3 } else { 1 };
        assert_eq!(kills, expected, "{point}");
    }
}

/// Failed before: the first refusal of a file another program holds (an antivirus, an
/// indexer) ended the deletion, the world left partly deleted. The elapsed time is a lower bound
/// of the waits between the attempts, never of the machine's speed.
#[cfg(windows)]
#[test]
fn a_file_held_by_another_program_is_waited_for_before_a_deletion_stops() {
    let temp = TempDir::new("store", "held-file");
    let content = shipped_content();
    let id = create(&new_world(&temp.0, "Held", Some(3), &content)).unwrap();
    let database = temp.0.join(&id).join(DATABASE_FILE);
    fs::write(&database, b"data").unwrap();
    let holder = crate::test_support::hold_against_removal(&database);
    let started = std::time::Instant::now();
    let error = delete(&temp.0, &id).unwrap_err();
    let waited = started.elapsed();
    assert!(
        matches!(&error, StoreError::Io { path, .. } if *path == database),
        "{error}"
    );
    assert!(waited.as_millis() >= 500, "gave up after {waited:?}");
    drop(holder);
    delete(&temp.0, &id).unwrap();
    assert!(!temp.0.join(&id).exists());
}

#[test]
fn slugs_fold_accents_and_symbols_and_reserved_names_get_a_suffix() {
    assert_eq!(slug("Château de Glace"), "chateau-de-glace");
    assert_eq!(slug("--Œuvre__Ñ!!"), "oeuvre-n");
    assert_eq!(slug("!!!"), "world");
    assert_eq!(slug("日本"), "world");
    assert_eq!(folder_ids("con").next().as_deref(), Some("con-2"));
    assert_eq!(folder_ids("my-world").nth(1).as_deref(), Some("my-world-2"));
}

proptest! {
    /// Whatever the player types, the slug is a valid world name (a Windows device name
    /// aside, which its first suffix fixes), it keeps room for every suffix, and a valid
    /// display name survives `display_name_or` unchanged.
    #[test]
    fn every_slug_is_a_world_name_with_room_for_its_suffixes(name in "\\PC{0,64}") {
        let slug = slug(&name);
        let first = folder_ids(&slug).next();
        let suffixed = format!("{slug}-2");
        prop_assert!(
            validate_world_name(&slug).is_ok() || first.as_deref() == Some(suffixed.as_str()),
            "{name:?} -> {slug:?}"
        );
        prop_assert!(validate_world_name(&format!("{slug}-999")).is_ok(), "{slug:?}");
        if let Ok(valid) = validate_display_name(&name) {
            prop_assert_eq!(display_name_or(valid, "id"), valid);
            prop_assert!(valid.chars().count() <= MAX_DISPLAY_NAME_CHARS);
        }
    }
}

/// A world chosen in a list and deleted since is refused when opened, and nothing is made
/// again in its place.
#[test]
fn opening_a_missing_chosen_world_creates_nothing() {
    let temp = TempDir::new("store", "missing");
    let content = shipped_content();
    let result = open_or_create(&WorldRequest {
        worlds_dir: &temp.0,
        name: "gone",
        display_name: None,
        existing_only: true,
        seed: &Sourced::new(1, ConfigOrigin::Default),
        allow_cheats: &Sourced::new(false, ConfigOrigin::Default),
        on_death: &Sourced::new(None, ConfigOrigin::Default),
        mode: &Sourced::new(None, ConfigOrigin::Default),
        pack: &content.1,
        registry: &content.0,
        now_utc: folder::utc_now(),
    });
    assert!(
        matches!(result, Err(WorldFolderError::NoSuchWorld { .. })),
        "{result:?}"
    );
    assert!(!temp.0.join("gone").exists(), "not even a folder");
}

/// A world created with cheats allowed says so in its `world.ron` and in the list;
/// one created without, too.
#[test]
fn a_new_worlds_cheats_are_written_and_listed() {
    let temp = TempDir::new("store", "cheats");
    let content = shipped_content();
    let cheats = create(&NewWorld {
        allow_cheats: true,
        ..new_world(&temp.0, "Creative", Some(1), &content)
    })
    .unwrap();
    let plain = create(&new_world(&temp.0, "Survival", Some(2), &content)).unwrap();
    assert!(meta(&temp.0, &cheats).allow_cheats);
    assert!(!meta(&temp.0, &plain).allow_cheats);
    let listed = list(&temp.0).unwrap();
    let allowed = |id: &str| {
        listed
            .iter()
            .find(|world| world.id == id)
            .map(|world| world.allow_cheats)
    };
    assert_eq!(allowed(&cheats), Some(true));
    assert_eq!(allowed(&plain), Some(false));
}

/// ADR 0072: the add-on packs of a new world are written and listed; a pack that is not
/// installed makes no world, and leaves no folder behind.
#[test]
fn a_new_worlds_packs_are_written_and_listed() {
    let temp = TempDir::new("store", "packs");
    let mut content = shipped_content();
    let plain = create(&new_world(&temp.0, "Plain", Some(1), &content)).unwrap();
    content.1.packs.add_ons = std::collections::BTreeSet::from(["lamps".to_owned()]);
    let modded = create(&new_world(&temp.0, "Modded", Some(1), &content)).unwrap();
    assert_eq!(meta(&temp.0, &modded).packs, content.1.packs.add_ons);
    let listed = list(&temp.0).unwrap();
    let packs = |id: &str| {
        listed
            .iter()
            .find(|world| world.id == id)
            .unwrap()
            .packs
            .len()
    };
    assert_eq!((packs(&plain), packs(&modded)), (0, 1));

    content.1.packs.absent = content.1.packs.add_ons.clone();
    let error = create(&new_world(&temp.0, "Absent", Some(1), &content)).unwrap_err();
    assert!(error.to_string().contains("`lamps`"), "{error}");
    assert!(!temp.0.join("absent").exists());
}

/// Review of ADR 0072: packs whose land makes no world refuse the new one before a folder is
/// claimed for it. Failed before: each try left one more folder holding `world.lock` alone, that
/// no list shows and no delete takes.
#[test]
fn packs_that_make_no_land_leave_no_folder() {
    let temp = TempDir::new("store", "no-land");
    let shipped = shipped_content();
    let mut unmerged = shipped.clone();
    unmerged.1.merged = Err("two packs write `plains`".to_owned());
    let mut too_high = shipped;
    let settings = too_high.1.merged.as_mut().unwrap();
    settings.shape.height.value = game_content::worldgen::FieldNode::Const(500.0);
    settings.shape.height.range = (-512.0, 512.0);
    for content in [&unmerged, &too_high] {
        for _ in 0..2 {
            let error = create(&new_world(&temp.0, "New", Some(1), content)).unwrap_err();
            assert!(error.to_string().contains("no new world"), "{error}");
            assert!(!temp.0.join("new").exists() && !temp.0.join("new-2").exists());
        }
    }
}

/// The list reads whether a cheat was used from the world's database, without
/// opening the world.
#[test]
fn the_list_says_whether_a_cheat_was_used() {
    let temp = TempDir::new("store", "cheats-used");
    let content = shipped_content();
    let id = create(&NewWorld {
        allow_cheats: true,
        ..new_world(&temp.0, "Creative", Some(1), &content)
    })
    .unwrap();
    let used = |temp: &TempDir| list(&temp.0).unwrap()[0].cheats_used;
    // Never started: no database, no mark.
    assert!(!used(&temp));
    let path = temp.0.join(&id).join(DATABASE_FILE);
    let mut db =
        game_persistence::WorldDb::open(&path, game_persistence::DbSettings::default()).unwrap();
    assert!(!used(&temp), "started, no cheat yet");
    db.client
        .set_meta_blocking(MetaKey::CheatsUsed, "2026-12-13T10:00:00Z".to_owned())
        .unwrap();
    // Read while the world is open, then closed.
    assert!(used(&temp));
    db.writer.shutdown().unwrap();
    assert!(used(&temp));
}

/// A name given later is the one shown and announced; the folder and `world.ron` stay as they were, and so does a held world.
#[test]
fn a_renamed_world_shows_its_new_name_and_keeps_its_folder() {
    let temp = TempDir::new("store", "rename");
    let content = shipped_content();
    let id = create(&new_world(&temp.0, "Frist", Some(42), &content)).unwrap();
    let settings = fs::read(temp.0.join(&id).join(WORLD_FILE)).unwrap();
    for name in ["  First  ", "Premier été"] {
        rename(&temp.0, &id, name).unwrap();
        let worlds = list(&temp.0).unwrap();
        assert_eq!(worlds.len(), 1);
        assert_eq!(
            (worlds[0].id.as_str(), worlds[0].name.as_str()),
            (id.as_str(), name.trim())
        );
        assert_eq!(
            start(&temp.0, &id, &content).unwrap().meta.name,
            name.trim()
        );
    }
    assert_eq!(
        fs::read(temp.0.join(&id).join(WORLD_FILE)).unwrap(),
        settings
    );

    let shown = || list(&temp.0).unwrap().remove(0).name;
    for wrong in ["", "  ", "a\nb", &"x".repeat(MAX_DISPLAY_NAME_CHARS + 1)] {
        assert!(matches!(
            rename(&temp.0, &id, wrong),
            Err(StoreError::InvalidName(_))
        ));
    }
    assert!(matches!(
        rename(&temp.0, "gone", "A"),
        Err(StoreError::NotFound(_))
    ));
    assert!(matches!(
        rename(&temp.0, "../first", "A"),
        Err(StoreError::InvalidName(_))
    ));
    let held = folder::lock(&temp.0.join(&id), &id).unwrap();
    assert!(matches!(
        rename(&temp.0, &id, "A"),
        Err(StoreError::Folder(WorldFolderError::Locked { .. }))
    ));
    drop(held);
    assert_eq!(shown(), "Premier été");
    delete(&temp.0, &id).unwrap();
}

/// What is no name is as if there were none, and is replaced by the next one.
#[test]
fn a_damaged_name_shows_the_first_one() {
    let temp = TempDir::new("store", "bad-name");
    let content = shipped_content();
    let id = create(&new_world(&temp.0, "First", Some(42), &content)).unwrap();
    let file = temp.0.join(&id).join(label::NAME_FILE);
    let shown = || list(&temp.0).unwrap().remove(0).name;
    let long = vec![b'a'; 2_000_000];
    for bytes in [&b""[..], b"  ", b"a\nb", b"\xff\xfe", &long] {
        fs::write(&file, bytes).unwrap();
        assert_eq!(shown(), "First");
        assert_eq!(start(&temp.0, &id, &content).unwrap().meta.name, "First");
    }
    rename(&temp.0, &id, "Second").unwrap();
    assert_eq!(shown(), "Second");
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    assert_eq!(shown(), "First");
    assert!(rename(&temp.0, &id, "Third").is_err());
    assert!(!temp.0.join(&id).join(label::TEMP_FILE).exists());
}

/// The game killed while it renames: the name before, and the next one goes through.
#[test]
fn a_kill_during_a_renaming_keeps_the_name_before() {
    let temp = TempDir::new("store", "kill-rename");
    let content = shipped_content();
    let id = create(&new_world(&temp.0, "Killed", Some(42), &content)).unwrap();
    assert_eq!(
        kill_store("rename", label::NAME_WRITTEN, 1, &temp.0),
        ChildEnd::Killed
    );
    assert_eq!(list(&temp.0).unwrap()[0].name, "Killed");
    rename(&temp.0, &id, "Other").unwrap();
    assert_eq!(list(&temp.0).unwrap()[0].name, "Other");
}
