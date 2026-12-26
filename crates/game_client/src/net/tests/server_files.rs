//! A server's files over the real handshake: a client that lacks one gets it, draws the
//! session from a folder of its own, and joins.

use std::fs;
use std::path::{Path, PathBuf};

use bevy::prelude::*;
use game_sim::Blocks;

use super::edits::Game;
use crate::content::default_content_dir;
use crate::net::ServerFiles;
use crate::screens::ContentDir;

const PACKS: [&str; 2] = ["mossholm", "mossholm_survival"];

fn copy(from: &Path, to: &Path) {
    if from.is_dir() {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            copy(&entry.path(), &to.join(entry.file_name()));
        }
    } else {
        fs::copy(from, to).unwrap();
    }
}

#[test]
fn a_client_downloads_what_it_lacks_and_draws_the_session_from_it() {
    let folder = std::env::temp_dir().join(format!("voxel-download-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    let server_content = folder.join("server");
    for pack in PACKS {
        copy(
            &default_content_dir().join(pack),
            &server_content.join(pack),
        );
    }
    // A file the client's own content has not.
    let added = PathBuf::from("mossholm/assets/lang/fr.ron");
    fs::copy(
        server_content.join("mossholm/assets/lang/en.ron"),
        server_content.join(&added),
    )
    .unwrap();

    let mut game = Game::new();
    game.server.insert_resource(
        game_server::ServedAssets::read(&server_content, &PACKS.map(str::to_owned)).unwrap(),
    );
    let mut joiner = game.extra_client(3, 6003);
    joiner.app.insert_resource(ServerFiles {
        program: default_content_dir(),
        store: Some(folder.join("cache")),
    });
    for _ in 0..600 {
        game.step_with(&mut [&mut joiner.app]);
        if joiner.app.world().contains_resource::<Blocks>() {
            break;
        }
    }
    assert!(joiner.app.world().contains_resource::<Blocks>(), "joined");
    let session = joiner.app.world().resource::<ContentDir>().0.clone();
    assert!(session.starts_with(folder.join("cache")), "{session:?}");
    assert_eq!(
        fs::read(session.join(&added)).unwrap(),
        fs::read(server_content.join(&added)).unwrap()
    );
    // Only what it lacked was kept.
    assert_eq!(fs::read_dir(folder.join("cache/files")).unwrap().count(), 1);
    let _ = fs::remove_dir_all(&folder);
}
