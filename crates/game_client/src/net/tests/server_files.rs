//! A server's files over the real handshake: a client that lacks one gets it, draws the
//! session from a folder of its own, and joins.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bevy::prelude::*;
use game_content::assets::AssetManifest;
use game_protocol::{
    AssetManifestBytes, AssetPartBytes, PreGameToClient, RegistrySnapshot, SnapshotPayload,
    WireContentHash,
};
use game_sim::Blocks;

use super::edits::Game;
use super::{Net, app_state, net_phase, told};
use crate::AppState;
use crate::content::ContentDir;
use crate::content::default_content_dir;
use crate::net::ClientPhase;
use crate::net::ServerFiles;
use crate::net::connection::ConnectionSettings;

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
    // Its files are compared and written behind the frame, in the time of the clock: each step leaves it some, as a frame
    // does, or all of them would be over before a slow disk has read anything. Fewer than the client waits for.
    for _ in 0..1_500 {
        game.step_with(&mut [&mut joiner.app]);
        if joiner.app.world().contains_resource::<Blocks>() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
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

/// A connected client that has a content folder, so that it asks a server for its files.
fn taking_files() -> Net {
    Net::connected(|client| {
        client.insert_resource(ConnectionSettings {
            pre_game_timeout_ms: 5_000,
            ..Default::default()
        });
        client.insert_resource(ServerFiles {
            program: default_content_dir(),
            store: None,
        });
    })
}

/// The shipped registry, announced with a list of files of hash `assets`, and its snapshot.
fn handshake(net: &Net, assets: WireContentHash) -> (PreGameToClient, PreGameToClient) {
    let built = game_content::snapshot::build_snapshot(
        &net.registry,
        &Default::default(),
        &Default::default(),
        &Default::default(),
        &Default::default(),
        &game_content::gauges::GaugeTable::default(),
        &Default::default(),
        &game_content::modes::ModeTable::default(),
    )
    .unwrap();
    (
        PreGameToClient::Announce {
            content_hash: WireContentHash(built.hash.0),
            packs: told(&[]),
            assets: Some(assets),
        },
        PreGameToClient::Snapshot(RegistrySnapshot {
            decompressed_len: built.preimage_len,
            payload: SnapshotPayload::try_from(built.compressed).unwrap(),
        }),
    )
}

#[test]
fn a_snapshot_before_the_files_are_here_is_ignored() {
    let mut net = taking_files();
    let (announce, snapshot) = handshake(&net, WireContentHash([7; 32]));
    net.send_pre_game(announce);
    net.send_pre_game(snapshot);
    for _ in 0..30 {
        net.step();
    }
    assert!(!net.client.world().contains_resource::<Blocks>());
}

#[test]
fn a_list_that_is_not_the_announced_one_ends_the_connection() {
    let mut net = taking_files();
    let (announce, _) = handshake(&net, WireContentHash([7; 32]));
    net.send_pre_game(announce);
    let mut other = AssetManifest::default();
    other.add("ns/pack.ron", b"p").unwrap();
    let bytes = AssetManifestBytes::new(other.encode().unwrap()).unwrap();
    net.send_pre_game(PreGameToClient::Manifest(bytes));
    net.step_until(|net| app_state(&net.client) == AppState::Title);
}

/// Parts nobody asked for do not keep a silent server's client waiting.
#[test]
fn a_message_out_of_turn_does_not_put_off_the_deadline() {
    let mut net = taking_files();
    let (announce, _) = handshake(&net, WireContentHash([7; 32]));
    net.send_pre_game(announce);
    for _ in 0..300 {
        if app_state(&net.client) == AppState::Title {
            break;
        }
        // The server notices that the client left a frame before the client is on the title.
        let linked = net.server.world().get_entity(net.link).is_ok();
        if linked && *net_phase(&net.client) != ClientPhase::AwaitingAnnounce {
            net.send_pre_game(PreGameToClient::AssetPart {
                file: 0,
                offset: 0,
                bytes: AssetPartBytes::new(vec![0]).unwrap(),
            });
        }
        net.step();
    }
    assert_eq!(app_state(&net.client), AppState::Title);
}
