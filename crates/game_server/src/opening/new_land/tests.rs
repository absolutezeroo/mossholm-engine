//! A world an older generator made, on real worlds: refused with its token and nothing written, listed
//! so, gone on with after a backup with that token only, once; what was explored kept as it was.

use std::fs;

use bevy::prelude::App;
use game_persistence::{MetaChange, Request, Rewrite, TickBatch};
use game_voxel::{BlockId, ChunkPos, ChunkRevision};

use super::*;
use crate::opening::missing_content::MissingContentError;
use crate::opening::missing_content::tests::{backups, commit, content, store, world_with_extras};
use crate::opening::{BACKUPS_DIR, OpenedStore};
use crate::test_support::{TempDir, uniform_checkpoint, worlds_config};
use crate::world::{SavedBlocks, WORLD_FILE, WorldBlocks};
use crate::{ServerWorld, StartConsents};

const OLDER: u32 = GENERATOR_VERSION - 1;

/// Opens the world, does `act` with it and closes it.
fn with_world<T>(worlds: &TempDir, act: impl FnOnce(&mut LoadedWorld) -> T) -> T {
    let OpenedStore { mut world, closer } = store(worlds, &content(&[]), None).unwrap();
    let done = act(&mut world);
    drop(world);
    closer.close().unwrap();
    done
}

/// Starts the world as both binaries do, up to its spawn area; whether the fluid of its generated
/// chunks is then looked at.
fn start(worlds: &TempDir, consent: Option<&ConsentToken>) -> anyhow::Result<(ServerWorld, bool)> {
    let mut config = worlds_config(&worlds.0);
    config.spawn_pregen_radius.value = 1;
    let consents = StartConsents {
        new_land: consent,
        ..StartConsents::default()
    };
    with_world(worlds, |world| {
        let spawn = crate::generate_world(&config, world, consents)?.spawn;
        let mut app = App::new();
        let blocks = SavedBlocks::of(std::sync::Arc::new(world.registry.clone()));
        app.insert_resource(WorldBlocks(blocks));
        crate::follow_content_change(&mut app, &world.report);
        let distrusts = app.world().resource::<WorldBlocks>().0.distrusts_fluid();
        Ok((spawn, distrusts))
    })
}

fn refusal(worlds: &TempDir, consent: Option<&ConsentToken>) -> String {
    start(worlds, consent).err().unwrap().to_string()
}

fn folder(worlds: &TempDir) -> PathBuf {
    worlds.0.join("default")
}

/// Makes the closed world one the generator's version `version` made.
fn made_by(worlds: &TempDir, version: u32) {
    let path = folder(worlds).join(WORLD_FILE);
    let text = fs::read_to_string(&path).unwrap();
    let edited = text.replacen(
        &format!("worldgen_algorithm: {GENERATOR_VERSION},"),
        &format!("worldgen_algorithm: {version},"),
        1,
    );
    assert_ne!(edited, text);
    fs::write(&path, edited).unwrap();
}

fn record_version(worlds: &TempDir, value: &str) {
    with_world(worlds, |world| {
        let rewrite = Request::Rewrite(Rewrite {
            meta: vec![MetaChange {
                key: MetaKey::LandVersion,
                value: Some(value.to_owned()),
            }],
            ..Rewrite::default()
        });
        world.database.0.call_blocking(rewrite).unwrap();
    });
}

/// Failed before: a world of an older generator could never be opened again.
#[test]
fn a_world_of_an_older_generator_goes_on_with_its_token_after_a_backup() {
    let worlds = TempDir::new("new-land", "accepted");
    let (fresh, distrusts) = start(&worlds, None).unwrap();
    assert!(!distrusts);
    assert_eq!(new_land(&folder(&worlds)).unwrap(), None);
    // What a player went to there: no generator ever writes a chunk full of one block here.
    let explored: ChunkPos = *fresh.spawn_area.iter().next().unwrap();
    with_world(&worlds, |world| {
        let checkpoints = vec![uniform_checkpoint(explored, ChunkRevision(0), BlockId(1))];
        commit(
            world,
            TickBatch {
                checkpoints,
                ..TickBatch::default()
            },
        );
    });
    made_by(&worlds, OLDER);

    let listed = new_land(&folder(&worlds)).unwrap().unwrap();
    assert_eq!(listed.from, OLDER);
    let refused = refusal(&worlds, None);
    let command = format!("--accept-new-land={}", listed.token);
    assert!(
        refused.contains("explored or built is kept") && refused.contains(&command),
        "{refused}"
    );
    let another = ConsentToken::for_new_land("another", OLDER, GENERATOR_VERSION);
    let wrong = refusal(&worlds, Some(&another));
    assert!(wrong.contains("is not this one"), "{wrong}");
    assert!(backups(&worlds).is_empty(), "nothing done unasked");
    assert_eq!(new_land(&folder(&worlds)).unwrap().unwrap(), listed);

    let (opened, distrusts) = start(&worlds, Some(&listed.token)).unwrap();
    assert_eq!(opened.on_disk, [(explored, 0)], "kept as it was");
    assert!(distrusts, "where the two lands meet, fluid may flow");
    let made = backups(&worlds);
    let [backup] = made.as_slice() else {
        panic!("{made:?}");
    };
    assert!(backup.to_string_lossy().ends_with(BACKUP_KIND));
    assert!(backup.join(WORLD_FILE).is_file());
    // The backup is the world before: it still asks.
    let copy = game_persistence::peek_meta(&backup.join(DATABASE_FILE), MetaKey::LandVersion);
    assert_eq!(copy.unwrap(), None);

    // Asked once: it opens as any other from now on, its fluid still looked at.
    assert_eq!(new_land(&folder(&worlds)).unwrap(), None);
    assert!(start(&worlds, None).unwrap().1);
    let left = refusal(&worlds, Some(&listed.token));
    assert!(left.contains("remove the --accept-new-land"), "{left}");
    assert_eq!(backups(&worlds).len(), 1);
}

/// Nobody went anywhere in a world never started: nothing to ask, nothing to back up.
#[test]
fn a_world_never_started_goes_on_without_asking() {
    let worlds = TempDir::new("new-land", "never-started");
    drop(crate::opening::missing_content::tests::opened(&worlds));
    made_by(&worlds, OLDER);
    assert_eq!(new_land(&folder(&worlds)).unwrap(), None);
    start(&worlds, None).unwrap();
    assert!(!folder(&worlds).join(BACKUPS_DIR).exists());
    assert_eq!(new_land(&folder(&worlds)).unwrap(), None);
}

/// A world that went on with a newer build's land, or whose record cannot be read, never opens with a
/// guess, whatever the token.
#[test]
fn a_newer_land_or_a_damaged_record_is_refused() {
    let worlds = TempDir::new("new-land", "newer");
    start(&worlds, None).unwrap();
    record_version(&worlds, "999");
    let refused = refusal(&worlds, None);
    assert!(refused.contains("version 999"), "{refused}");
    let token = ConsentToken::for_new_land("default", 999, GENERATOR_VERSION);
    assert_eq!(refusal(&worlds, Some(&token)), refused);
    assert_eq!(
        new_land(&folder(&worlds)).unwrap_err().to_string(),
        refused,
        "listed with the same reason"
    );
    assert!(backups(&worlds).is_empty());

    assert!(land_version(Some("three"), GENERATOR_VERSION).is_err());
    assert_eq!(land_version(Some("2"), 1).unwrap(), 2);
    assert_eq!(land_version(None, 1).unwrap(), 1);
}

/// Stopped after its backup and before the record: it asks again with the same token, and nothing was
/// done.
#[test]
fn a_consent_interrupted_after_the_backup_is_asked_again() {
    let worlds = TempDir::new("new-land", "interrupted");
    start(&worlds, None).unwrap();
    made_by(&worlds, OLDER);
    let listed = new_land(&folder(&worlds)).unwrap().unwrap();
    with_world(&worlds, |world| {
        back_up_open_world(world, BACKUP_KIND, "interrupted", ("versions", Vec::new())).unwrap();
    });
    assert_eq!(new_land(&folder(&worlds)).unwrap().unwrap(), listed);
    assert!(refusal(&worlds, None).contains("--accept-new-land"));
    start(&worlds, Some(&listed.token)).unwrap();
    assert_eq!(backups(&worlds).len(), 2);
}

/// A world missing content whose land is older asks for each in turn, and neither token does for
/// the other.
#[test]
fn missing_content_and_new_land_are_asked_one_after_the_other() {
    let worlds = TempDir::new("new-land", "both");
    world_with_extras(&worlds);
    made_by(&worlds, OLDER);
    let land = new_land(&folder(&worlds)).unwrap().unwrap().token;
    let gone = content(&[]);
    let Err(MissingContentError::NeedsConsent { token, .. }) = store(&worlds, &gone, None) else {
        panic!("opened without asking for the blocks");
    };
    assert!(
        matches!(
            store(&worlds, &gone, Some(&land)),
            Err(MissingContentError::WrongToken { .. })
        ),
        "the token of the land removes nothing"
    );
    let OpenedStore { mut world, closer } = store(&worlds, &gone, Some(&token)).unwrap();
    let asked = accept_new_land(&mut world, None);
    assert!(matches!(asked, Err(NewLandError::NeedsConsent { .. })));
    let wrong = accept_new_land(&mut world, Some(&token));
    assert!(matches!(wrong, Err(NewLandError::WrongToken { .. })));
    accept_new_land(&mut world, Some(&land)).unwrap();
    assert_eq!(world.report.land_version, GENERATOR_VERSION);
    drop(world);
    closer.close().unwrap();
}
