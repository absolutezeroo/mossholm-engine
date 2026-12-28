use super::*;
use crate::test_support::TempDir;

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
