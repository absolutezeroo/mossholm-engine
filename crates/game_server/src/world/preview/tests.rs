use super::*;
use crate::opening::{OpenedStore, open_world_database};
use crate::test_support::{TempDir, shipped_content, worlds_config};
use crate::world::open_world;

/// A worlds folder with the folder of one world, `home`, whose picture is `bytes`.
fn with_picture(test: &str, bytes: &[u8]) -> TempDir {
    let temp = TempDir::new("preview", test);
    fs::create_dir(temp.0.join("home")).unwrap();
    fs::write(temp.0.join("home").join(PREVIEW_FILE), bytes).unwrap();
    temp
}

#[test]
fn a_picture_is_read_as_it_was_listed() {
    let temp = with_picture("read", b"picture");
    let listed = stamp(&temp.0.join("home")).expect("a picture");
    assert_eq!(listed.bytes, 7);
    assert_eq!(read_preview(&temp.0, "home", listed).unwrap(), b"picture");

    fs::write(temp.0.join("home").join(PREVIEW_FILE), b"another picture").unwrap();
    let error = read_preview(&temp.0, "home", listed).unwrap_err();
    assert!(matches!(error, PreviewError::Changed), "{error}");
}

/// An old world, a folder of that name, and a name that leaves the worlds folder: no picture, no panic.
#[test]
fn what_is_no_picture_is_not_read() {
    let temp = with_picture("none", b"");
    let listed = stamp(&temp.0.join("home")).unwrap();
    fs::create_dir(temp.0.join("old")).unwrap();
    assert_eq!(stamp(&temp.0.join("old")), None);
    let error = read_preview(&temp.0, "old", listed).unwrap_err();
    assert!(matches!(error, PreviewError::NotAFile), "{error}");

    fs::create_dir_all(temp.0.join("odd").join(PREVIEW_FILE)).unwrap();
    assert_eq!(stamp(&temp.0.join("odd")), None);

    let error = read_preview(&temp.0, "../home", listed).unwrap_err();
    assert!(matches!(error, PreviewError::InvalidName(_)), "{error}");
}

#[test]
fn a_picture_too_large_is_refused_before_it_is_read() {
    let temp = with_picture("large", b"");
    let dir = temp.0.join("home");
    // Of that size without a byte written.
    let file = File::create(dir.join(PREVIEW_FILE)).unwrap();
    file.set_len(MAX_PREVIEW_BYTES + 1).unwrap();
    let listed = stamp(&dir).unwrap();
    let error = read_preview(&temp.0, "home", listed).unwrap_err();
    assert!(matches!(error, PreviewError::TooLarge(_)), "{error}");
}

#[cfg(unix)]
#[test]
fn a_link_is_never_followed() {
    let temp = with_picture("link", b"mine");
    fs::create_dir(temp.0.join("trap")).unwrap();
    let target = temp.0.join("home").join(PREVIEW_FILE);
    std::os::unix::fs::symlink(&target, temp.0.join("trap").join(PREVIEW_FILE)).unwrap();
    assert_eq!(stamp(&temp.0.join("trap")), None);
}

#[test]
fn a_new_picture_takes_the_place_of_the_one_before() {
    let temp = with_picture("write", b"old");
    let dir = temp.0.join("home");
    // Left by a write that was interrupted.
    fs::write(dir.join(TEMP_FILE), b"half of o").unwrap();
    write(&dir, b"new picture").unwrap();
    assert_eq!(fs::read(dir.join(PREVIEW_FILE)).unwrap(), b"new picture");
    assert!(!dir.join(TEMP_FILE).exists());
}

/// Whatever step fails, the picture there was stays whole and nothing is left beside it.
#[test]
fn a_picture_that_cannot_be_written_leaves_the_one_before() {
    let temp = with_picture("fails", b"old");
    let dir = temp.0.join("home");
    let large = vec![0; usize::try_from(MAX_PREVIEW_BYTES).unwrap() + 1];
    assert!(matches!(
        write(&dir, &large).unwrap_err(),
        PreviewError::TooLarge(_)
    ));
    // Its own place is taken by a folder.
    fs::create_dir(dir.join(TEMP_FILE)).unwrap();
    write(&dir, b"new").unwrap_err();
    assert_eq!(fs::read(dir.join(PREVIEW_FILE)).unwrap(), b"old");

    // So is that of the picture: nothing is left half way.
    let dir = temp.0.join("odd");
    fs::create_dir_all(dir.join(PREVIEW_FILE).join("inside")).unwrap();
    write(&dir, b"new").unwrap_err();
    assert!(!dir.join(TEMP_FILE).exists());
    write(&temp.0.join("gone"), b"new").unwrap_err();
}

/// The picture is written once the world is saved, and nothing of it changes how the world closes: without
/// one, with one that cannot be kept, it is saved, unlocked and opens again.
#[test]
fn a_world_closes_the_same_with_or_without_its_picture() {
    let worlds = TempDir::new("preview", "close");
    let config = worlds_config(&worlds.0);
    let (registry, pack) = shipped_content();
    let close = |picture: Option<&[u8]>| {
        let opened = open_world(&config.world_to_open(), &registry, &pack).unwrap();
        let OpenedStore { world, closer } =
            open_world_database(&config.world_store_settings(), opened, &registry).unwrap();
        let dir = world.dir.clone();
        drop(world);
        let picture = picture.map(<[u8]>::to_vec);
        closer.close_with(|| picture).unwrap();
        dir
    };
    let dir = close(None);
    assert_eq!(stamp(&dir), None);
    close(Some(b"first"));
    assert_eq!(fs::read(dir.join(PREVIEW_FILE)).unwrap(), b"first");
    close(None);
    assert_eq!(fs::read(dir.join(PREVIEW_FILE)).unwrap(), b"first", "kept");
    fs::create_dir(dir.join(TEMP_FILE)).unwrap();
    close(Some(b"second"));
    assert_eq!(fs::read(dir.join(PREVIEW_FILE)).unwrap(), b"first", "kept");
    close(None);
}
