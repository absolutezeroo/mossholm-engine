use std::collections::BTreeSet;

use game_persistence::PlayerLookup;

use super::*;
use crate::open_world;
use crate::opening::{OpenedStore, open_world_database};
use crate::test_support::{TempDir, shipped_content, worlds_config};

fn open(worlds: &TempDir) -> OpenedStore {
    let config = worlds_config(&worlds.0);
    let (registry, pack) = shipped_content();
    let opened = open_world(&config.world_to_open(), &registry, &pack).unwrap();
    open_world_database(&config.world_store_settings(), opened, &registry).unwrap()
}

#[test]
fn the_grid_is_walked_ring_by_ring_without_a_repeat() {
    let cells: Vec<(i32, i32)> = squares().take(25).collect();
    assert_eq!(cells[0], (0, 0));
    assert_eq!(cells.iter().collect::<BTreeSet<_>>().len(), 25);
    assert!(cells[..9].iter().all(|&(x, z)| x.abs().max(z.abs()) <= 1));
    assert!(cells.iter().all(|&(x, z)| x.abs().max(z.abs()) <= 2));
}

/// The players are far from each other, each found again under its client's identity, and a
/// world that has players is never scattered.
#[test]
fn scattered_players_come_back_far_from_each_other() {
    let worlds = TempDir::new("scatter", "apart");
    let mut store = open(&worlds);
    scatter_players(&mut store.world, 12, 2_000, 1_000_000).unwrap();
    store.closer.close().unwrap();

    let mut store = open(&worlds);
    let mut feet: Vec<BlockPos> = Vec::new();
    for client in 1_000_000..1_000_012 {
        let key = IdentityKey::dev_client(client);
        let found = store.world.player_loads.0.load_blocking(key).unwrap();
        let PlayerLookup::Found(saved) = found else {
            panic!("client {client} was not saved");
        };
        feet.push(saved.snapshot.pos.block());
    }
    for (i, a) in feet.iter().enumerate() {
        for b in &feet[..i] {
            let apart = a.x.abs_diff(b.x).max(a.z.abs_diff(b.z));
            assert!(apart >= 1_000, "{a:?} and {b:?}");
        }
    }
    let again = scatter_players(&mut store.world, 1, 2_000, 5).unwrap_err();
    assert!(again.to_string().contains("already has players"), "{again}");
    store.closer.close().unwrap();
}
