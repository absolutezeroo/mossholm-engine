use std::sync::Mutex;
use std::sync::mpsc;

use super::*;

/// The writes a fake disk received: `(text, backup)`.
type Log = Arc<Mutex<Vec<(String, bool)>>>;

/// A fake disk recording each write; the first one waits until `release` is sent, so the
/// test can queue requests behind a write in progress.
fn blocking_disk() -> (WriteFn, Log, mpsc::Sender<()>) {
    let log: Log = Arc::default();
    let (release, released) = mpsc::channel::<()>();
    let released = Mutex::new(Some(released));
    let recorded = Arc::clone(&log);
    let write: WriteFn = Arc::new(move |_path, text, backup| {
        if let Some(wait) = released.lock().unwrap().take() {
            wait.recv().unwrap();
        }
        recorded.lock().unwrap().push((text.to_owned(), backup));
        Ok(())
    });
    (write, log, release)
}

fn wait_until(mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// While a write is in progress, later requests are coalesced: only the latest text is written
/// after it, in order, and a replaced request reports nothing.
#[test]
fn the_latest_text_wins_and_writes_never_reorder() {
    let (write, log, release) = blocking_disk();
    let mut writer = SettingsWriter::start(PathBuf::from("client.ron"), write).unwrap();
    let first = writer.request("a".to_owned(), false);
    // The thread has taken "a" and waits inside the write.
    wait_until(|| writer.shared.lock().writing);
    writer.request("b".to_owned(), false);
    let last = writer.request("c".to_owned(), false);
    release.send(()).unwrap();
    assert!(writer.flush(Duration::from_secs(5)));
    assert_eq!(
        *log.lock().unwrap(),
        [("a".to_owned(), false), ("c".to_owned(), false)]
    );
    let answered: Vec<u64> = writer
        .outcomes()
        .iter()
        .map(|outcome| outcome.request)
        .collect();
    assert_eq!(answered, [first, last]);
}

/// A backup asked by a request that a later one replaced is made by the later one.
#[test]
fn a_replaced_request_hands_its_backup_on() {
    let (write, log, release) = blocking_disk();
    let mut writer = SettingsWriter::start(PathBuf::from("client.ron"), write).unwrap();
    writer.request("a".to_owned(), false);
    wait_until(|| writer.shared.lock().writing);
    writer.request("b".to_owned(), true);
    writer.request("c".to_owned(), false);
    release.send(()).unwrap();
    assert!(writer.flush(Duration::from_secs(5)));
    assert_eq!(log.lock().unwrap()[1], ("c".to_owned(), true));
}

/// "Permission denied" (an antivirus or an indexer holding the file) is tried again a few
/// times; another error, or the same past the attempts, is reported.
#[test]
fn permission_denied_is_tried_again_then_reported() {
    let calls = Arc::new(Mutex::new(0_u32));
    let counted = Arc::clone(&calls);
    let flaky: WriteFn = Arc::new(move |_, _, _| {
        let mut calls = counted.lock().unwrap();
        *calls += 1;
        if *calls < 3 {
            Err(io::Error::from(io::ErrorKind::PermissionDenied))
        } else {
            Ok(())
        }
    });
    let mut writer = SettingsWriter::start(PathBuf::from("client.ron"), flaky).unwrap();
    writer.request("a".to_owned(), false);
    assert!(writer.flush(Duration::from_secs(5)));
    assert_eq!(*calls.lock().unwrap(), 3);
    assert_eq!(writer.outcomes()[0].error, None);

    let denied: WriteFn = Arc::new(|_, _, _| Err(io::Error::from(io::ErrorKind::PermissionDenied)));
    let mut writer = SettingsWriter::start(PathBuf::from("client.ron"), denied).unwrap();
    writer.request("a".to_owned(), false);
    assert!(writer.flush(Duration::from_secs(5)));
    assert!(writer.outcomes()[0].error.is_some());

    let other: WriteFn = Arc::new(|_, _, _| Err(io::Error::from(io::ErrorKind::NotFound)));
    let calls = Arc::new(Mutex::new(0_u32));
    let counted = Arc::clone(&calls);
    let once: WriteFn = Arc::new(move |path, text, backup| {
        *counted.lock().unwrap() += 1;
        other(path, text, backup)
    });
    let mut writer = SettingsWriter::start(PathBuf::from("client.ron"), once).unwrap();
    writer.request("a".to_owned(), false);
    assert!(writer.flush(Duration::from_secs(5)));
    assert_eq!(
        *calls.lock().unwrap(),
        1,
        "only permission denied is tried again"
    );
}

/// A write that fails still owes its backup: the text queued behind it makes it, or it would
/// replace the player's file without one. Once made, it is not made again.
#[test]
fn a_failed_write_hands_its_backup_on() {
    let (blocking, log, release) = blocking_disk();
    let failed = Mutex::new(false);
    let write: WriteFn = Arc::new(move |path, text, backup| {
        blocking(path, text, backup)?;
        if std::mem::replace(&mut *failed.lock().unwrap(), true) {
            Ok(())
        } else {
            Err(io::Error::other("the backup failed"))
        }
    });
    let mut writer = SettingsWriter::start(PathBuf::from("client.ron"), write).unwrap();
    writer.request("a".to_owned(), true);
    wait_until(|| writer.shared.lock().writing);
    writer.request("b".to_owned(), false);
    release.send(()).unwrap();
    assert!(writer.flush(Duration::from_secs(5)));
    writer.request("c".to_owned(), false);
    assert!(writer.flush(Duration::from_secs(5)));
    let backups: Vec<bool> = log.lock().unwrap().iter().map(|write| write.1).collect();
    assert_eq!(backups, [true, true, false]);
}

/// Windows names a file another program holds in three ways; `std` gives a kind to one only.
#[cfg(windows)]
#[test]
fn a_file_in_use_is_held() {
    for code in [5, 32, 33] {
        assert!(is_held(&io::Error::from_raw_os_error(code)), "{code}");
    }
    assert!(!is_held(&io::Error::from_raw_os_error(2)));
}

/// Dropping the writer writes what is pending (the game's exit never loses the last change).
#[test]
fn dropping_the_writer_writes_what_is_pending() {
    let (write, log, release) = blocking_disk();
    let mut writer = SettingsWriter::start(PathBuf::from("client.ron"), write).unwrap();
    writer.request("a".to_owned(), false);
    wait_until(|| writer.shared.lock().writing);
    writer.request("b".to_owned(), false);
    release.send(()).unwrap();
    drop(writer);
    assert_eq!(log.lock().unwrap().last().unwrap().0, "b");
}
