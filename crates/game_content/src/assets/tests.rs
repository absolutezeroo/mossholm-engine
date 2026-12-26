use super::*;

const PATH: &str = "my_mod/assets/textures/gui/panel.png";

#[test]
fn only_the_packs_asset_folders_travel() {
    for path in [
        PATH,
        "my_mod/assets/textures/blocks/thing.mossmeta",
        "my_mod/assets/ui/menus/pause.ron",
        "my_mod/assets/particles/thing.ron",
        "my_mod/assets/textures/particles/thing.png",
        "my_mod/assets/skies/thing.ron",
        "my_mod/assets/lang/en.ron",
        "my_mod/pack.ron",
        "my_mod/blocks/thing.ron",
        "my_mod/block_tags/group.ron",
        "my_mod/screens/thing.ron",
    ] {
        assert!(is_asset_path(path), "{path}");
    }
    let long = format!("my_mod/assets/blocks/{}.ron", "a".repeat(200));
    for path in [
        "",
        "my_mod/characters/thing.ron",
        "my_mod/items/thing.ron",
        "my_mod/blocks/nul.ron",
        "my_mod/assets/blocks/con/thing.ron",
        "com1/pack.ron",
        "my_mod/blocks/thing.png",
        "my_mod/blocks",
        "my_mod/pack.ron/thing.ron",
        "my_mod/world.ron",
        "pack.ron",
        "my_mod/assets/blocks",
        "my_mod/assets/thing.ron",
        "my_mod/assets/shaders/thing.wgsl",
        "my_mod/assets/textures/gui/panel.ron",
        "my_mod/assets/blocks/thing.ron.png",
        "my_mod/assets/blocks/.ron",
        "my_mod/assets/blocks/thing",
        "my_mod/assets/blocks//thing.ron",
        "my_mod/assets/blocks/../thing.ron",
        "my_mod/assets/../pack.ron",
        "../assets/blocks/thing.ron",
        "/my_mod/assets/blocks/thing.ron",
        "my_mod\\assets\\blocks\\thing.ron",
        "c:/assets/blocks/thing.ron",
        "My_mod/assets/blocks/thing.ron",
        long.as_str(),
    ] {
        assert!(!is_asset_path(path), "{path}");
    }
}

#[test]
fn a_file_is_taken_only_as_the_manifest_says() {
    let mut manifest = AssetManifest::default();
    manifest.add(PATH, b"bytes").unwrap();
    assert_eq!(manifest.total_bytes(), 5);
    assert_eq!(manifest.check(PATH, b"bytes"), Ok(()));
    for wrong in [&b"byte"[..], b"bytez", b"bytes and more"] {
        assert_eq!(
            manifest.check(PATH, wrong),
            Err(AssetError::Mismatch(PATH.to_owned()))
        );
    }
    assert!(matches!(
        manifest.check("my_mod/assets/blocks/thing.ron", b"bytes"),
        Err(AssetError::Unlisted(_))
    ));
}

#[test]
fn a_refused_entry_changes_nothing() {
    let mut manifest = AssetManifest::default();
    manifest.add(PATH, b"bytes").unwrap();
    let held = manifest.clone();
    let huge = AssetEntry {
        len: MAX_ASSET_FILE_BYTES + 1,
        hash: [0; 32],
    };
    assert_eq!(
        manifest.add(PATH, b"other"),
        Err(AssetError::Twice(PATH.to_owned()))
    );
    assert!(matches!(
        manifest.declare("my_mod/assets/blocks/big.ron", huge),
        Err(AssetError::FileTooLarge(_))
    ));
    assert!(matches!(
        manifest.add("../escape.ron", b""),
        Err(AssetError::Path(_))
    ));
    assert_eq!(manifest, held);
}

#[test]
fn the_caps_hold_over_the_whole_manifest() {
    let full = AssetEntry {
        len: MAX_ASSET_FILE_BYTES,
        hash: [0; 32],
    };
    let path = |number: usize| format!("my_mod/assets/blocks/thing_{number}.ron");
    let fit = usize::try_from(MAX_ASSET_TOTAL_BYTES / u64::from(MAX_ASSET_FILE_BYTES)).unwrap();
    let mut manifest = AssetManifest::default();
    for number in 0..fit {
        manifest.declare(&path(number), full).unwrap();
    }
    assert_eq!(
        manifest.declare(&path(fit), full),
        Err(AssetError::TooManyBytes)
    );

    let empty = AssetEntry {
        len: 0,
        hash: [0; 32],
    };
    let mut manifest = AssetManifest::default();
    for number in 0..MAX_ASSET_FILES {
        manifest.declare(&path(number), empty).unwrap();
    }
    assert_eq!(
        manifest.declare(&path(MAX_ASSET_FILES), empty),
        Err(AssetError::TooManyFiles)
    );
}

#[test]
fn the_hash_follows_the_files_not_the_order_they_were_listed_in() {
    let other = "my_mod/assets/lang/en.ron";
    let listed = |files: [(&str, &[u8]); 2]| {
        let mut manifest = AssetManifest::default();
        for (path, contents) in files {
            manifest.add(path, contents).unwrap();
        }
        manifest.hash()
    };
    let one = listed([(PATH, b"a"), (other, b"b")]);
    assert_eq!(one, listed([(other, b"b"), (PATH, b"a")]));
    assert_ne!(one, listed([(PATH, b"b"), (other, b"a")]));
    assert_ne!(one, AssetManifest::default().hash());
}

#[test]
fn a_manifest_is_read_as_it_was_written_and_nothing_else_is() {
    let mut manifest = AssetManifest::default();
    manifest.add(PATH, b"bytes").unwrap();
    manifest
        .add("my_mod/pack.ron", b"(id: \"my_mod\")")
        .unwrap();
    let encoded = manifest.encode().unwrap();
    assert_eq!(AssetManifest::decode(&encoded), Ok(manifest.clone()));
    for cut in 0..encoded.len() {
        assert!(AssetManifest::decode(&encoded[..cut]).is_err(), "{cut}");
    }
    let bomb = zstd::bulk::compress(&vec![0; MAX_ASSET_MANIFEST_BYTES + 1], 3).unwrap();
    assert!(AssetManifest::decode(&bomb).is_err());
    let escaping = vec![("../x.ron".to_owned(), 0_u32, [0_u8; 32])];
    let escaping = zstd::bulk::compress(&postcard::to_allocvec(&escaping).unwrap(), 3).unwrap();
    assert!(matches!(
        AssetManifest::decode(&escaping),
        Err(AssetError::Path(_))
    ));
}

#[test]
fn a_block_file_travels_as_its_tags_alone() {
    let source = br#"(color: (1, 2, 3), tags: ["ns:a", "ns:b"], placeable: false)"#;
    let served = served_form("ns/blocks/thing.ron", source).unwrap();
    assert_eq!(
        &*served,
        b"(color: (0, 0, 0), tags: [\"ns:a\", \"ns:b\"])\n"
    );
    // What it writes is a block file that says the same again.
    assert_eq!(served_form("ns/blocks/thing.ron", &served).unwrap(), served);
    let other = served_form("ns/assets/blocks/thing.ron", source).unwrap();
    assert_eq!(&*other, source);
    assert!(served_form("ns/blocks/thing.ron", b"(nonsense").is_err());
}
