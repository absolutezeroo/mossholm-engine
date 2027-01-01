use std::fs;
use std::io;
use std::path::Path;
use std::sync::Arc;

use super::super::disk::write_file_atomically;
use super::super::edit::change_setting;
use super::super::top_level;
use super::*;
use crate::video_options::view_distance::ViewDistance;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("game_client_store_{name}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// An app with the store of `path` (existing when `exists`) and the view distance.
fn app(path: &Path, exists: bool, forced: bool, read_only: Option<&str>, write: WriteFn) -> App {
    let mut app = App::new();
    app.insert_resource(ViewDistance::default());
    app.insert_resource(SettingsStore::new(
        StoreInfo {
            path: path.to_owned(),
            read_only: read_only.map(str::to_owned),
            exists,
            repaired: false,
        },
        ClientSettingsLayer::default(),
        if forced {
            vec![Forced {
                key: top_level::VIEW_DISTANCE,
                variable: "VOXEL_VIEW_DISTANCE",
                value: FieldValue::Int(8),
            }]
        } else {
            Vec::new()
        },
        write,
    ));
    app.add_plugins(plugin);
    app.update();
    app
}

fn real_disk() -> WriteFn {
    Arc::new(write_file_atomically)
}

fn set_view(app: &mut App, chunks: i64) {
    ask_view(app, chunks);
    app.update();
}

/// As the options do; refused for a value the environment forces.
fn ask_view(app: &mut App, chunks: i64) {
    let value = Some(FieldValue::Int(chunks));
    let _ = change_setting(app.world_mut(), top_level::VIEW_DISTANCE, value, Save::Now);
}

fn flush(app: &mut App) -> SaveStatus {
    let mut store = app.world_mut().resource_mut::<SettingsStore>();
    assert!(store.flush(Duration::from_secs(5)));
    store.status().clone()
}

/// What the player was told.
#[derive(Resource, Default)]
struct Told(Vec<PlayerMessage>);

/// A view distance changed in game is written to the file, and nothing is written before a
/// change (the start-up value is not one).
#[test]
fn a_view_distance_changed_in_game_is_saved() {
    let dir = temp_dir("saved");
    let path = dir.join("client.ron");
    let mut app = app(&path, false, false, None, real_disk());
    assert_eq!(flush(&mut app).saved, 0);
    assert!(!path.exists(), "nothing changed, nothing written");
    set_view(&mut app, 20);
    let status = flush(&mut app);
    assert_eq!(
        status,
        SaveStatus {
            saved: 1,
            error: None
        }
    );
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains("view_distance: 20"), "{text}");
    // No temporary file is left beside it.
    let names: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, ["client.ron"]);
}

/// A value an environment variable forces is never written, nor anything to a file the game
/// may not write.
#[test]
fn forced_values_and_read_only_files_are_never_written() {
    let dir = temp_dir("guards");
    let path = dir.join("client.ron");
    let mut forced = app(&path, false, true, None, real_disk());
    set_view(&mut forced, 20);
    assert_eq!(flush(&mut forced).saved, 0);
    let mut guarded = app(&path, false, false, Some("read-only"), real_disk());
    set_view(&mut guarded, 20);
    assert_eq!(flush(&mut guarded).saved, 0);
    assert!(!path.exists());
}

/// The first save replacing an existing file keeps it as `.bak`, never twice a session: the
/// backup stays the player's file from before the game ran.
#[test]
fn the_backup_is_made_once_a_session() {
    let dir = temp_dir("backup");
    let path = dir.join("client.ron");
    fs::write(&path, "(version: 1)").unwrap();
    let mut app = app(&path, true, false, None, real_disk());
    set_view(&mut app, 20);
    flush(&mut app);
    set_view(&mut app, 24);
    assert_eq!(flush(&mut app).saved, 2);
    let bak = fs::read_to_string(dir.join("client.ron.bak")).unwrap();
    assert_eq!(bak, "(version: 1)");
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("view_distance: 24")
    );
}

/// The frame the game exits in waits for the last change to be written, on a slow disk too.
#[test]
fn the_last_change_is_written_when_the_game_exits() {
    let dir = temp_dir("exit");
    let path = dir.join("client.ron");
    let slow: WriteFn = Arc::new(|path, text, backup| {
        std::thread::sleep(Duration::from_millis(200));
        write_file_atomically(path, text, backup)
    });
    let mut app = app(&path, false, false, None, slow);
    ask_view(&mut app, 20);
    app.world_mut().write_message(AppExit::Success);
    app.update();
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains("view_distance: 20"), "{text}");
}

/// A save that failed is written at exit once the disk works again, without another change.
#[test]
fn a_failed_save_is_tried_again_at_exit() {
    let dir = temp_dir("retried");
    let path = dir.join("client.ron");
    let broken = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let failing = Arc::clone(&broken);
    let write: WriteFn = Arc::new(move |path, text, backup| {
        if failing.load(std::sync::atomic::Ordering::SeqCst) {
            Err(io::Error::other("disk full"))
        } else {
            write_file_atomically(path, text, backup)
        }
    });
    let mut app = app(&path, false, false, None, write);
    set_view(&mut app, 20);
    assert!(flush(&mut app).error.is_some());
    broken.store(false, std::sync::atomic::Ordering::SeqCst);
    app.world_mut().write_message(AppExit::Success);
    app.update();
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains("view_distance: 20"), "{text}");
}

/// The file deleted while the game runs is written again: there is nothing to back up.
#[test]
fn a_file_deleted_in_game_is_written_again() {
    let dir = temp_dir("deleted");
    let path = dir.join("client.ron");
    let mut app = app(&path, true, false, None, real_disk());
    set_view(&mut app, 20);
    assert_eq!(
        flush(&mut app),
        SaveStatus {
            saved: 1,
            error: None
        }
    );
    assert!(path.exists());
    assert!(!dir.join("client.ron.bak").exists());
}

/// A failed save is the status' error (shown, never swallowed) until one succeeds.
#[test]
fn a_failed_save_is_reported_until_one_succeeds() {
    let dir = temp_dir("failed");
    let path = dir.join("client.ron");
    let fail = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let failing = Arc::clone(&fail);
    let write: WriteFn = Arc::new(move |path, text, backup| {
        if failing.load(std::sync::atomic::Ordering::SeqCst) {
            Err(io::Error::other("disk full"))
        } else {
            write_file_atomically(path, text, backup)
        }
    });
    let mut app = app(&path, false, false, None, write);
    app.init_resource::<Told>().add_observer(
        |tell: On<'_, '_, Tell>, mut told: ResMut<'_, Told>| told.0.push(tell.event().0.clone()),
    );
    set_view(&mut app, 20);
    let status = flush(&mut app);
    assert_eq!(status.saved, 0);
    assert!(status.error.unwrap().contains("disk full"));
    // The player is told why, then nothing more until another save fails.
    app.update();
    let told = app.world().resource::<Told>().0.clone();
    assert!(
        !told.is_empty()
            && told.iter().all(|told| matches!(
                told,
                PlayerMessage::SettingsNotSaved { reason } if reason.contains("disk full")
            )),
        "{told:?}"
    );
    app.update();
    assert_eq!(app.world().resource::<Told>().0, told);
    fail.store(false, std::sync::atomic::Ordering::SeqCst);
    set_view(&mut app, 24);
    assert_eq!(
        flush(&mut app),
        SaveStatus {
            saved: 1,
            error: None
        }
    );
}
