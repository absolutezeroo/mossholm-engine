use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use super::*;

/// A folder of the test's own, removed with it.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "voxel-server-files-{}-{number}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn holding(files: &[(&str, &str)]) -> Self {
        let folder = Self::new();
        for (path, contents) in files {
            write(&folder.0.join(path), contents.as_bytes()).unwrap();
        }
        folder
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// In the order of their paths, as a manifest numbers them.
const SERVER: [(&str, &str); 4] = [
    ("ns/assets/lang/en.ron", "words"),
    ("ns/pack.ron", "pack"),
    ("ns/tags/blocks/a.ron", "same"),
    ("ns/tags/blocks/b.ron", "same"),
];

fn manifest() -> AssetManifest {
    let mut manifest = AssetManifest::default();
    for (path, contents) in SERVER {
        manifest.add(path, contents.as_bytes()).unwrap();
    }
    manifest
}

#[test]
fn a_client_with_the_same_files_asks_for_none_and_reads_its_own() {
    let content = Folder::holding(&SERVER);
    let cache = Folder::new();
    let store = Store::new(cache.0.clone());
    let fetch = Fetch::new(manifest(), &content.0, Some(&store));
    assert!(fetch.request().is_none());
    assert!(fetch.is_done());
    assert_eq!(
        fetch.session_folder(&content.0, Some(&store)).unwrap(),
        None
    );
}

#[test]
fn what_is_missing_comes_in_parts_and_is_read_from_a_folder_of_the_session() {
    let content = Folder::holding(&[
        ("ns/pack.ron", "pack"),
        ("ns/assets/lang/en.ron", "other words"),
        ("ns/assets/blocks/mine.ron", "not the server's"),
        ("ns/assets/models/a.glb", "a model"),
    ]);
    let cache = Folder::new();
    let store = Store::new(cache.0.clone());
    let mut fetch = Fetch::new(manifest(), &content.0, Some(&store));
    // The language file differs, and `same` is asked once for its two paths.
    assert_eq!(fetch.request(), Some(AssetSet::of([0, 2])));
    assert_eq!(fetch.progress(), (0, 9));
    assert!(fetch.part(0, 0, b"wor").unwrap().is_none());
    for (file, offset, bytes) in [(0, 3, &b"ds"[..]), (2, 0, b"same")] {
        let (entry, contents) = fetch.part(file, offset, bytes).unwrap().unwrap();
        store.keep(entry, &contents);
    }
    assert!(fetch.is_done());
    assert_eq!(fetch.progress(), (9, 9));

    let folder = fetch
        .session_folder(&content.0, Some(&store))
        .unwrap()
        .unwrap();
    let folder_path = folder.path().to_path_buf();
    for (path, contents) in SERVER {
        assert_eq!(
            fs::read_to_string(folder_path.join(path)).unwrap(),
            contents
        );
    }
    assert_eq!(
        fs::read_to_string(folder_path.join("ns/assets/models/a.glb")).unwrap(),
        "a model"
    );
    assert!(!folder_path.join("ns/assets/blocks/mine.ron").exists());
    drop(folder);
    assert!(!folder_path.exists(), "removed once nothing holds it");

    // Kept for the next time.
    assert!(
        Fetch::new(manifest(), &content.0, Some(&store))
            .request()
            .is_none()
    );
}

#[test]
fn a_part_that_was_not_asked_or_does_not_hold_is_refused_and_nothing_is_kept() {
    let content = Folder::new();
    let cache = Folder::new();
    let store = Store::new(cache.0.clone());
    let fresh = || Fetch::new(manifest(), &content.0, Some(&store));
    for (file, offset, bytes) in [
        (1, 0, &b"pack"[..]),
        (0, 1, b"ords"),
        (0, 0, b"words and more"),
        (0, 0, b""),
        (0, 0, b"wrong"),
        (9, 0, b"x"),
    ] {
        assert!(
            fresh().part(file, offset, bytes).is_err(),
            "{file} {offset} {bytes:?}"
        );
    }
    assert!(!cache.0.join("files").exists());
}

#[test]
fn the_folder_is_built_of_what_came_even_when_nothing_is_cached() {
    let content = Folder::new();
    let cache = Folder::new();
    let store = Store::new(cache.0.clone());
    let mut fetch = Fetch::new(manifest(), &content.0, Some(&store));
    for (file, bytes) in [(0, &b"words"[..]), (1, b"pack"), (2, b"same")] {
        fetch.part(file, 0, bytes).unwrap().unwrap();
    }
    let folder = fetch
        .session_folder(&content.0, Some(&store))
        .unwrap()
        .unwrap();
    for (path, contents) in SERVER {
        assert_eq!(
            fs::read_to_string(folder.path().join(path)).unwrap(),
            contents
        );
    }
}

#[test]
fn a_damaged_file_of_the_cache_is_asked_again() {
    let content = Folder::new();
    let cache = Folder::new();
    let store = Store::new(cache.0.clone());
    let entry = AssetEntry::of(b"words").unwrap();
    store.put(entry, b"words").unwrap();
    let asked = || Fetch::new(manifest(), &content.0, Some(&store)).request();
    assert_eq!(asked(), Some(AssetSet::of([1, 2])));
    fs::write(store.file(entry), "wordz").unwrap();
    assert_eq!(asked(), Some(AssetSet::of([0, 1, 2])));
}

#[test]
fn pruning_keeps_the_files_in_use_and_the_budget() {
    let cache = Folder::new();
    let store = Store::new(cache.0.clone());
    let old = AssetEntry::of(b"old old old").unwrap();
    store.put(old, b"old old old").unwrap();
    let used = AssetEntry::of(b"words").unwrap();
    store.put(used, b"words").unwrap();
    store.prune(0, &manifest());
    assert!(!store.file(old).exists());
    assert!(store.file(used).exists());
}

#[test]
fn a_tiny_file_costs_a_block_of_the_budget() {
    let cache = Folder::new();
    let store = Store::new(cache.0.clone());
    let entries = [b"a", b"b", b"c"].map(|contents| {
        let entry = AssetEntry::of(contents).unwrap();
        store.put(entry, contents).unwrap();
        entry
    });
    store.prune(2 * LEAST_FILE_COST, &AssetManifest::default());
    let kept = entries.iter().filter(|entry| store.file(**entry).exists());
    assert_eq!(kept.count(), 2);
}

#[test]
fn the_programs_own_block_files_are_compared_as_a_server_sends_them() {
    let whole = r#"(color: (1, 2, 3), tags: ["ns:a"], placeable: false)"#;
    let content = Folder::holding(&[("ns/blocks/a.ron", whole)]);
    let mut listed = AssetManifest::default();
    let served = served_form("ns/blocks/a.ron", whole.as_bytes()).unwrap();
    listed.add("ns/blocks/a.ron", &served).unwrap();
    let fetch = Fetch::new(listed, &content.0, None);
    assert!(fetch.request().is_none());
    assert_eq!(fetch.session_folder(&content.0, None).unwrap(), None);
}

#[test]
fn without_a_folder_only_a_server_with_the_same_files_is_drawn() {
    let content = Folder::new();
    let fetch = Fetch::new(manifest(), &content.0, None);
    assert!(fetch.request().is_some());
    assert!(matches!(
        fetch.session_folder(&content.0, None),
        Err(FetchError::NoFolder)
    ));
}
