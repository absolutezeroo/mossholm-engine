use std::path::PathBuf;

use super::*;
use crate::test_support::TempDir;

fn write(dir: &TempDir, path: &str, contents: &[u8]) {
    let path: PathBuf = dir.0.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

fn served(files: &[(&str, Vec<u8>)]) -> ServedAssets {
    let dir = TempDir::new("served-assets", "files");
    for (path, contents) in files {
        write(&dir, path, contents);
    }
    ServedAssets::read(&dir.0, &["ns".to_owned()]).unwrap()
}

#[test]
fn only_the_listed_packs_data_files_are_served() {
    let served = served(&[
        ("ns/pack.ron", b"p".to_vec()),
        (
            "ns/blocks/a.ron",
            b"(color: (1, 2, 3), mining: (ticks: 1))".to_vec(),
        ),
        ("ns/items/a.ron", b"no".to_vec()),
        ("ns/tags/blocks/a.ron", b"t".to_vec()),
        ("ns/tags/items/a.ron", b"no".to_vec()),
        ("ns/assets/textures/blocks/a.png", b"ttt".to_vec()),
        ("ns/assets/textures/blocks/notes.txt", b"no".to_vec()),
        ("ns/assets/models/a.glb", b"no".to_vec()),
        ("ns/world/worldgen.ron", b"no".to_vec()),
        ("other/pack.ron", b"no".to_vec()),
    ]);
    let manifest = AssetManifest::decode(served.manifest.as_bytes()).unwrap();
    let paths: Vec<&str> = manifest.iter().map(|(path, _)| path).collect();
    assert_eq!(
        paths,
        [
            "ns/assets/textures/blocks/a.png",
            "ns/blocks/a.ron",
            "ns/pack.ron",
            "ns/tags/blocks/a.ron"
        ]
    );
    assert_eq!(served.hash, WireContentHash(manifest.hash()));
    // Each place of the list holds that file.
    for (place, (path, _)) in manifest.iter().enumerate() {
        manifest.check(path, &served.files[place]).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn a_link_out_of_the_pack_is_not_served() {
    let dir = TempDir::new("served-assets", "links");
    write(&dir, "ns/pack.ron", b"p");
    write(&dir, "secret/world.ron", b"the seed");
    write(&dir, "secret/blocks/world.ron", b"the seed");
    std::fs::create_dir_all(dir.0.join("ns/assets/ui")).unwrap();
    let out = dir.0.join("secret");
    std::os::unix::fs::symlink(out.join("world.ron"), dir.0.join("ns/assets/ui/a.ron")).unwrap();
    std::os::unix::fs::symlink(&out, dir.0.join("ns/screens")).unwrap();
    // A link above a folder that travels (`tags/blocks`).
    std::os::unix::fs::symlink(&out, dir.0.join("ns/tags")).unwrap();
    let served = ServedAssets::read(&dir.0, &["ns".to_owned()]).unwrap();
    assert_eq!(served.files.len(), 1);
}

#[test]
fn a_file_past_the_cap_stops_the_reading() {
    let dir = TempDir::new("served-assets", "large");
    write(
        &dir,
        "ns/tags/blocks/a.ron",
        &vec![0; MAX_ASSET_FILE_BYTES as usize + 1],
    );
    assert!(matches!(
        ServedAssets::read(&dir.0, &["ns".to_owned()]),
        Err(ServedAssetsError::Asset(AssetError::FileTooLarge(_)))
    ));
}

#[test]
fn one_request_is_taken_after_the_list_and_only_of_files_it_has() {
    let served = served(&[("ns/pack.ron", b"p".to_vec())]);
    let one = AssetSet::of([0]);
    let mut download = AssetDownload::default();
    assert!(!download.ask(&one, &served), "before the list");
    download.manifest_sent = true;
    assert!(download.ask(&one, &served));
    assert!(!download.ask(&one, &served), "a second request");

    let mut download = AssetDownload {
        manifest_sent: true,
        ..AssetDownload::default()
    };
    assert!(!download.ask(&AssetSet::of([0, 1]), &served));
    assert!(download.next_parts(&served, u64::MAX).is_empty());
}

#[test]
fn the_parts_are_the_files_asked_in_order_within_the_budget() {
    let large: Vec<u8> = (0..2 * ASSET_PART_LEN + 5).map(|i| i as u8).collect();
    let served = served(&[
        ("ns/tags/blocks/a.ron", large.clone()),
        ("ns/tags/blocks/b.ron", Vec::new()),
        ("ns/tags/blocks/c.ron", b"c".to_vec()),
    ]);
    let mut download = AssetDownload {
        manifest_sent: true,
        ..AssetDownload::default()
    };
    assert!(download.ask(&AssetSet::of([0, 1, 2]), &served));
    assert_eq!(download.ticks_allowed(), 8);
    assert!(download.next_parts(&served, 0).is_empty());
    let mut got = Vec::new();
    // One part past the budget at most: a budget of one byte sends one part.
    loop {
        let parts = download.next_parts(&served, 1);
        if parts.is_empty() {
            break;
        }
        assert_eq!(parts.len(), 1);
        for part in parts {
            let PreGameToClient::AssetPart {
                file,
                offset,
                bytes,
            } = part
            else {
                panic!("{part:?}");
            };
            got.push((file, offset as usize, bytes.as_bytes().to_vec()));
        }
    }
    let places: Vec<(u16, usize, usize)> = got
        .iter()
        .map(|(file, offset, bytes)| (*file, *offset, bytes.len()))
        .collect();
    assert_eq!(
        places,
        [
            (0, 0, ASSET_PART_LEN),
            (0, ASSET_PART_LEN, ASSET_PART_LEN),
            (0, 2 * ASSET_PART_LEN, 5),
            (1, 0, 0),
            (2, 0, 1),
        ]
    );
    let first: Vec<u8> = got[..3]
        .iter()
        .flat_map(|(.., bytes)| bytes.clone())
        .collect();
    assert_eq!(first, large);
}
