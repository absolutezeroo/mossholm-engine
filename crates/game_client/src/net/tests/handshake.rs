//! The pre-game seen from the client: the announcement and the snapshot, awaited, installed,
//! refused or ignored, and the deadlines of the entry.

use bevy::prelude::*;
use game_net::PreGameChannel;
use game_protocol::{
    PreGameToClient, PreGameToServer, RegistrySnapshot, SnapshotPayload, WireContentHash,
};
use game_sim::{Blocks, Items};
use game_voxel::BlockRegistry;
use lightyear::prelude::MessageSender;

use super::{Net, app_state, net_phase, told};
use crate::AppState;
use crate::net::{ClientPhase, ServerPacks};
use crate::player::control::LocalPlayer;

/// A client leaving a server after five seconds without its content or its player.
fn impatient(client: &mut App) {
    client.insert_resource(crate::net::connection::ConnectionSettings {
        pre_game_timeout_ms: 5_000,
        ..Default::default()
    });
}

/// Connected to a server that never announces its content, the client runs with
/// no registry (nothing that reads it runs, nothing panics), waits in `AwaitingAnnounce`, and
/// leaves at its pre-game timeout.
#[test]
fn a_client_waits_for_the_announcement_then_leaves_a_silent_server() {
    use lightyear::prelude::client::Disconnected;

    let mut net = Net::connected(impatient);
    // Two seconds of a five-second timeout (connecting took fewer than 90 steps): still
    // waiting, so the timeout, not something else, ends it below.
    for _ in 0..60 {
        net.step();
    }
    assert_eq!(*net_phase(&net.client), ClientPhase::AwaitingAnnounce);
    assert!(!net.client.world().contains_resource::<Blocks>());
    net.step_until(|net| {
        net.client
            .world()
            .get::<Disconnected>(net.client_entity)
            .is_some()
    });
    net.step();
    net.step_until(|net| app_state(&net.client) == AppState::Title);
}

/// A server that takes the client's `Ready` and then neither creates its player nor says why
/// (this one never does): the client leaves at the same deadline, and the title says so. It
/// stayed on the loading screen for ever.
#[test]
fn a_client_whose_player_never_comes_leaves_at_its_deadline() {
    let mut net = Net::with_client(impatient);
    assert_eq!(*net_phase(&net.client), ClientPhase::InGame);
    net.step_until(|net| app_state(&net.client) == AppState::Title);
    let notice = net.client.world().resource::<crate::MenuNotice>();
    assert!(
        notice.0.contains("did not let you into the world"),
        "{notice:?}"
    );
}

/// The deadline ends when the player is there: a session is never cut by it later.
#[test]
fn the_entry_deadline_ends_once_the_player_is_there() {
    let mut net = Net::with_client(impatient);
    net.client.world_mut().spawn(LocalPlayer);
    // Ten seconds of a five-second deadline.
    for _ in 0..300 {
        net.step();
    }
    assert_eq!(app_state(&net.client), AppState::Session);
    assert_eq!(*net_phase(&net.client), ClientPhase::InGame);
}

/// The handshake installs the registry; leaving the server removes it.
#[test]
fn the_registry_is_installed_in_game_and_removed_when_the_client_leaves() {
    use lightyear::prelude::client::Disconnect;

    let mut net = Net::new();
    assert_eq!(*net_phase(&net.client), ClientPhase::InGame);
    // The snapshot carries no aliases.
    assert_eq!(
        net.client.world().resource::<Blocks>().0,
        net.registry.without_aliases()
    );
    // The item types are the server's too (ADR 0023).
    assert!(!net.items.is_empty());
    let told: Vec<_> = (net.items.iter())
        .map(|(_, item)| {
            let mut item = item.clone();
            // Of how it wears, only how many uses it takes: the rest is the server's.
            item.durability = item.uses().map(game_content::items::Durability::of);
            item
        })
        .collect();
    let items = &net.client.world().resource::<Items>().0;
    assert!(items.iter().map(|(_, item)| item).eq(&told));
    // And the bodies (ADR 0055), numbered as the server numbers them.
    assert_eq!(
        *net.client.world().resource::<game_sim::Bodies>(),
        game_sim::Bodies::of_packs(&net.bodies).unwrap()
    );
    let entity = net.client_entity;
    net.client.world_mut().trigger(Disconnect { entity });
    net.step_until(|net| app_state(&net.client) == AppState::Title);
    net.step();
    assert!(!net.client.world().contains_resource::<Blocks>());
    assert!(!net.client.world().contains_resource::<Items>());
}

/// Audit 2, COMPOSANTS-04: a client says what its files get wrong about the blocks of the server,
/// when their registry arrives; a file for a block the server lacks is no mistake (ADR 0012,
/// decision D11), and the client plays on.
#[test]
fn a_look_that_does_not_fit_the_servers_block_is_told() {
    use crate::block_textures::look_files::LookFiles;
    use crate::block_textures::look_files::tests::look_files;
    use game_content::test_support::{GAME_DIR, GAME_PACK_ID};

    // The door's property is `open`.
    let door = r#"(textures: all("stone"), states: [
        (when: { "opened": true }, textures: all("dirt")),
        (when: { "open": true }, textures: all("dirt")),
    ])"#;
    let stray = r#"(textures: all("stone"))"#;
    let looks = [("no_such_block.ron", stray), ("oak_door.ron", door)];
    let files = LookFiles::new(
        vec![look_files(GAME_DIR, GAME_PACK_ID, &looks)],
        Vec::new(),
        std::collections::BTreeMap::new(),
    );
    let net = Net::with_client(|client| {
        client.insert_resource(files);
    });
    assert_eq!(*net_phase(&net.client), ClientPhase::InGame);
    let told = &net.client.world().resource::<LookFiles>().told;
    let expected = format!(
        "{GAME_DIR}/assets/blocks/oak_door.ron:2: states[0].when: expected a property of the \
         block and values it has"
    );
    assert_eq!(told.iter().collect::<Vec<_>>(), [&expected]);
}

/// Server: the `Ready`s received.
#[derive(Resource, Default)]
struct ReadyCount(usize);

fn count_ready(
    mut links: Query<'_, '_, &mut lightyear::prelude::MessageReceiver<PreGameToServer>>,
    mut count: ResMut<'_, ReadyCount>,
) {
    for mut receiver in &mut links {
        count.0 += receiver
            .receive()
            .filter(|message| matches!(message, PreGameToServer::Ready { .. }))
            .count();
    }
}

/// An announcement once the registry is installed is out of turn: the
/// client keeps its registry and answers no second `Ready`.
#[test]
fn a_second_announcement_is_ignored() {
    let mut net = Net::connected(|_| {});
    net.server
        .init_resource::<ReadyCount>()
        .add_systems(Update, count_ready);
    net.complete_handshake();
    net.step_until(|net| net.server.world().resource::<ReadyCount>().0 == 1);
    let content_hash = WireContentHash([7; 32]);
    net.server
        .world_mut()
        .get_mut::<MessageSender<PreGameToClient>>(net.link)
        .unwrap()
        .send::<PreGameChannel>(PreGameToClient::Announce {
            content_hash,
            packs: told(&["elsewhere"]),
            assets: None,
        });
    for _ in 0..30 {
        net.step();
    }
    assert_eq!(net.server.world().resource::<ReadyCount>().0, 1);
    assert_eq!(*net_phase(&net.client), ClientPhase::InGame);
    // The packs of the first, one of which is not installed here.
    assert_eq!(
        net.client.world().resource::<ServerPacks>().0,
        ["mossholm", "somewhere"].map(str::to_owned).into()
    );
    // The snapshot carries no aliases.
    assert_eq!(
        net.client.world().resource::<Blocks>().0,
        net.registry.without_aliases()
    );
}

/// A snapshot whose content is not the announced one (a well-formed snapshot of
/// another registry) is refused: the client installs nothing and disconnects itself.
#[test]
fn a_tampered_snapshot_disconnects_the_client() {
    use lightyear::prelude::client::Disconnected;

    let mut net = Net::connected(|_| {});
    let announced = game_content::content_hash(
        &net.registry,
        &net.items,
        &net.bodies,
        &net.screens,
        &net.skies,
        &game_content::gauges::GaugeTable::default(),
        &Default::default(),
        &game_content::modes::ModeTable::default(),
    );
    let air_only = BlockRegistry::new(vec![game_voxel::registry::BlockDef {
        name: game_voxel::AIR_NAME.to_owned(),
        flags: game_voxel::BlockFlags::default(),
        color: [0; 3],
    }])
    .unwrap();
    let other = game_content::snapshot::build_snapshot(
        &air_only,
        &Default::default(),
        &Default::default(),
        &Default::default(),
        &Default::default(),
        &game_content::gauges::GaugeTable::default(),
        &Default::default(),
        &game_content::modes::ModeTable::default(),
    )
    .unwrap();
    net.send_pre_game(PreGameToClient::Announce {
        content_hash: WireContentHash(announced.0),
        packs: told(&[]),
        assets: None,
    });
    net.send_pre_game(PreGameToClient::Snapshot(RegistrySnapshot {
        decompressed_len: other.preimage_len,
        payload: SnapshotPayload::try_from(other.compressed).unwrap(),
    }));
    net.step_until(|net| {
        net.client
            .world()
            .get::<Disconnected>(net.client_entity)
            .is_some()
    });
    net.step();
    assert!(!net.client.world().contains_resource::<Blocks>());
    net.step_until(|net| app_state(&net.client) == AppState::Title);
}

/// Each of its values may be, but no body can be made of them (its eyes above it, ADR 0055): refused
/// as the rest of a snapshot, nothing of it installed.
#[test]
fn a_body_that_cannot_be_disconnects_the_client() {
    use lightyear::prelude::client::Disconnected;

    let mut net = Net::connected(|_| {});
    let blind = game_content::bodies::Body {
        height: Some(4096),
        eyes: Some(8192),
        ..Default::default()
    };
    let bodies =
        game_content::bodies::PackBodies::new(vec![("a:blind".to_owned(), blind)], Some(0))
            .unwrap();
    let built = game_content::snapshot::build_snapshot(
        &net.registry,
        &net.items,
        &bodies,
        &Default::default(),
        &Default::default(),
        &game_content::gauges::GaugeTable::default(),
        &Default::default(),
        &game_content::modes::ModeTable::default(),
    )
    .unwrap();
    net.send_pre_game(PreGameToClient::Announce {
        content_hash: WireContentHash(built.hash.0),
        packs: told(&[]),
        assets: None,
    });
    net.send_pre_game(PreGameToClient::Snapshot(RegistrySnapshot {
        decompressed_len: built.preimage_len,
        payload: SnapshotPayload::try_from(built.compressed).unwrap(),
    }));
    net.step_until(|net| {
        net.client
            .world()
            .get::<Disconnected>(net.client_entity)
            .is_some()
    });
    net.step();
    let world = net.client.world();
    assert!(!world.contains_resource::<Blocks>() && !world.contains_resource::<Items>());
    assert_eq!(
        *world.resource::<game_sim::Bodies>(),
        game_sim::Bodies::default()
    );
}

/// The snapshot of a registry holding air alone: well formed, and never the core's.
fn air_only_snapshot() -> RegistrySnapshot {
    let air_only = BlockRegistry::new(vec![game_voxel::registry::BlockDef {
        name: game_voxel::AIR_NAME.to_owned(),
        flags: game_voxel::BlockFlags::default(),
        color: [0; 3],
    }])
    .unwrap();
    let built = game_content::snapshot::build_snapshot(
        &air_only,
        &Default::default(),
        &Default::default(),
        &Default::default(),
        &Default::default(),
        &game_content::gauges::GaugeTable::default(),
        &Default::default(),
        &game_content::modes::ModeTable::default(),
    )
    .unwrap();
    RegistrySnapshot {
        decompressed_len: built.preimage_len,
        payload: SnapshotPayload::try_from(built.compressed).unwrap(),
    }
}

/// The shipped registry's announcement and snapshot.
fn shipped_handshake(registry: &BlockRegistry) -> (PreGameToClient, PreGameToClient) {
    let built = game_content::snapshot::build_snapshot(
        registry,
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
            assets: None,
        },
        PreGameToClient::Snapshot(RegistrySnapshot {
            decompressed_len: built.preimage_len,
            payload: SnapshotPayload::try_from(built.compressed).unwrap(),
        }),
    )
}

/// A snapshot nobody requested (no announcement before it) is ignored.
#[test]
fn an_unrequested_snapshot_is_ignored() {
    let mut net = Net::connected(|_| {});
    let (_, snapshot) = shipped_handshake(&net.registry.clone());
    net.send_pre_game(snapshot);
    for _ in 0..30 {
        net.step();
    }
    assert!(!net.client.world().contains_resource::<Blocks>());
    assert_eq!(*net_phase(&net.client), ClientPhase::AwaitingAnnounce);
}

/// Once installed, another snapshot changes nothing and gets no second
/// `Ready`.
#[test]
fn a_second_snapshot_after_the_installation_is_ignored() {
    let mut net = Net::connected(|_| {});
    net.server
        .init_resource::<ReadyCount>()
        .add_systems(Update, count_ready);
    net.complete_handshake();
    net.step_until(|net| net.server.world().resource::<ReadyCount>().0 == 1);
    net.send_pre_game(PreGameToClient::Snapshot(air_only_snapshot()));
    for _ in 0..30 {
        net.step();
    }
    assert_eq!(net.server.world().resource::<ReadyCount>().0, 1);
    // The snapshot carries no aliases.
    assert_eq!(
        net.client.world().resource::<Blocks>().0,
        net.registry.without_aliases()
    );
}

/// After a refused snapshot nothing more is read from the connection, not
/// even a valid snapshot right behind it.
#[test]
fn a_valid_snapshot_after_a_refused_one_is_ignored() {
    use lightyear::prelude::client::Disconnected;

    let mut net = Net::connected(|_| {});
    net.server
        .init_resource::<ReadyCount>()
        .add_systems(Update, count_ready);
    let (announce, valid) = shipped_handshake(&net.registry.clone());
    net.send_pre_game(announce);
    net.send_pre_game(PreGameToClient::Snapshot(air_only_snapshot()));
    net.send_pre_game(valid);
    net.step_until(|net| {
        net.client
            .world()
            .get::<Disconnected>(net.client_entity)
            .is_some()
    });
    for _ in 0..10 {
        net.step();
    }
    assert!(!net.client.world().contains_resource::<Blocks>());
    net.step_until(|net| app_state(&net.client) == AppState::Title);
    assert_eq!(net.server.world().resource::<ReadyCount>().0, 0);
    // Nothing of the valid snapshot was used: its looks were never resolved.
    let appearances = net
        .client
        .world()
        .resource::<crate::terrain::chunks::Appearances>();
    assert_eq!(
        *appearances.0,
        game_voxel::appearance::BlockAppearances::default(),
        "the valid snapshot was installed"
    );
}
