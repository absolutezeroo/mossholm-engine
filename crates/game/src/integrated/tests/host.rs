//! What the host's own player and screens get from its server: the rights of the owner, the view
//! distance asked for, flying again after a save, the tick's metrics, the biomes' names.

use std::time::Duration;

use bevy::diagnostic::DiagnosticsStore;
use bevy::prelude::*;
use game_client::server_metrics::LatestServerMetrics;
use game_client::settings::ViewDistance;
use game_client::{GrantedViewDistance, server_metrics};
use game_server::ServerMetrics;
use game_sim::{FLY_SPEED_MAX, MoveAbilities};
use lightyear::prelude::{Controlled, Predicted};

use super::{TempWorlds, local_abilities, started, started_with_cheats, stop, update_until};
use crate::integrated::metrics::{BiomeNames, metrics_sample};

/// ADR 0026: the integrated server's host is the owner, which holds `mossholm.fly` at every fly
/// speed level (amendment of 2026-12-09, the roles decide), and the ability reaches
/// the client's predicted player, without `allow_flight`, in a world that allows cheats. Fails
/// without the `insert_world_rules` call (a server that never read its world's
/// rules grants no cheat).
#[test]
fn the_host_player_may_fly() {
    let worlds = TempWorlds::new("fly");
    let mut client = started_with_cheats(&worlds);
    update_until(&mut client, |app| local_abilities(app).is_some());
    assert_eq!(
        local_abilities(&mut client),
        Some(MoveAbilities {
            fly: true,
            max_fly_speed: FLY_SPEED_MAX,
            // The owner holds every capability, `mossholm.noclip` included.
            noclip: true,
            inert: false,
            aloft: false,
        })
    );
    stop(&mut client).unwrap();
}

/// ADR 0014, amendment of 2026-12-10: with the default configuration, the integrated server
/// grants a view distance of 24 to a client asking for 24: its cap is the code ceiling, not
/// the default `streaming_radius` of 8. The answer is the radius its stream now uses
/// (`ChunkStream::apply_view_request`); that the stream follows it is tested in `game_server`
/// (`tests/connection/`) and `game_client` (`net/tests/streaming.rs`), without generating
/// a radius of 24 in a debug build here.
#[test]
fn the_integrated_server_grants_the_requested_view_distance() {
    let worlds = TempWorlds::new("view");
    let mut client = started(&worlds);
    client.insert_resource(ViewDistance::from_clamped(24));
    let granted = |app: &mut App| app.world().resource::<GrantedViewDistance>().0;
    update_until(&mut client, |app| granted(app).is_some());
    assert_eq!(granted(&mut client), Some(24));
    stop(&mut client).unwrap();
}

/// The server thread publishes every tick's metrics, the client reads them into
/// `LatestServerMetrics` and the `server/...` diagnostics, and the connected player shows as
/// one client, with the name of the biome under its feet (the debug overlay's `Biome:` line).
#[test]
fn the_integrated_server_publishes_its_tick_metrics() {
    let worlds = TempWorlds::new("metrics");
    let mut client = started(&worlds);
    let latest = |app: &mut App| app.world().resource::<LatestServerMetrics>().0.clone();
    update_until(&mut client, |app| {
        latest(app).is_some_and(|m| m.clients == 1 && m.biome.is_some())
    });
    let sample = latest(&mut client).expect("published");
    assert!(sample.ticks >= 1);
    assert!(sample.slowest.total > Duration::ZERO);
    assert!(sample.chunks_loaded > 0, "the spawn area");
    let biome = sample.biome.expect("the host's biome");
    assert!(
        biome.contains(':'),
        "a biome's full name, as worldgen.ron writes it: {biome}"
    );
    let store = client.world().resource::<DiagnosticsStore>();
    assert!(
        store
            .get(&server_metrics::TICK_MS)
            .and_then(|d| d.value())
            .is_some()
    );
    stop(&mut client).unwrap();
}

/// Holds the fly button of a local player whose last tick flew.
fn keep_flying(
    mut players: Query<
        '_,
        '_,
        (&game_sim::MoveState, &mut game_net::MoveActionState),
        With<game_net::LocalInputMarker>,
    >,
) {
    for (state, mut action) in &mut players {
        if state.flying() {
            action.0 = game_net::MoveAction(game_protocol::MoveInput {
                yaw: 0,
                buttons: game_protocol::MoveInput::FLY,
                fly_speed: 0,
                modes: 0,
                pitch: 0,
            });
        }
    }
}

/// End to end with the real world database: the host flies up and the server
/// stops (its leave save records the flight); started again on the same world, its player
/// comes back where it was, still flying (restored by the server, replicated to the client's
/// predicted player), not on the ground.
#[test]
fn a_player_saved_flying_comes_back_flying() {
    use game_net::{LocalInputMarker, MoveAction, MoveActionState};
    use game_protocol::MoveInput;
    use game_sim::{MoveState, SimPos};

    let worlds = TempWorlds::new("fly-restore");
    let local = |app: &mut App| {
        app.world_mut()
            .query_filtered::<(&SimPos, &MoveState), (With<Controlled>, With<Predicted>)>()
            .iter(app.world())
            .next()
            .map(|(pos, state)| (pos.0, *state))
    };
    // The headless client has no camera, so it writes no input: hold one by hand.
    let hold = |app: &mut App, buttons: u8| {
        let world = app.world_mut();
        let mut inputs = world.query_filtered::<&mut MoveActionState, With<LocalInputMarker>>();
        for mut action in inputs.iter_mut(world) {
            action.0 = MoveAction(MoveInput {
                yaw: 0,
                buttons,
                fly_speed: 0,
                modes: 0,
                pitch: 0,
            });
        }
    };

    let mut client = started_with_cheats(&worlds);
    update_until(&mut client, |app| local(app).is_some());
    let ground = local(&mut client).unwrap().0;
    // Fly up, then hover, a block above what is asked at the end, since the server may have saved
    // the player up to a block from where the client last saw it. Up again if the client comes
    // down: on a busy machine the server hears a part of the climb late, and corrects it.
    let high = ground.y + 7 * game_voxel::SUB_BLOCK_UNITS;
    let mut hovering = 0;
    update_until(&mut client, |app| {
        let up = local(app).is_some_and(|(pos, state)| state.flying() && pos.y > high);
        let climbing = if up { 0 } else { MoveInput::JUMP };
        hold(app, MoveInput::FLY | climbing);
        hovering = if up { hovering + 1 } else { 0 };
        hovering > 30
    });
    let (left_at, state) = local(&mut client).unwrap();
    assert!(state.flying());
    stop(&mut client).unwrap();
    drop(client);

    let mut client = started_with_cheats(&worlds);
    // As the game's own input does (`seed_fly_toggle`): a player that appears flying keeps asking
    // to fly from its first tick. Without it, a busy machine that simulates a tick before the
    // look below sees it fall. It never makes a player fly that was not restored so.
    client.add_systems(
        FixedPreUpdate,
        keep_flying
            .in_set(game_net::WriteMoveInput)
            .run_if(not(lightyear::prelude::is_in_rollback)),
    );
    update_until(&mut client, |app| local(app).is_some());
    let (back_at, state) = local(&mut client).unwrap();
    assert!(state.flying(), "restored flying");
    // Hovering, the height barely changed between the last tick seen and the save.
    assert!(
        (back_at.y - left_at.y).abs() < game_voxel::SUB_BLOCK_UNITS,
        "{back_at:?} against {left_at:?}"
    );
    assert!(
        back_at.y > ground.y + 6 * game_voxel::SUB_BLOCK_UNITS,
        "not on the ground"
    );
    stop(&mut client).unwrap();
}

/// ADR 0031: in a world created without cheats the host does not fly, although
/// it is the owner (`mossholm.fly` is a cheat, removed from everyone's rights there).
#[test]
fn the_host_of_a_world_without_cheats_may_not_fly() {
    let worlds = TempWorlds::new("no-cheats");
    let mut client = started(&worlds);
    update_until(&mut client, |app| local_abilities(app).is_some());
    assert_eq!(local_abilities(&mut client), Some(MoveAbilities::default()));
    stop(&mut client).unwrap();
}

/// The debug overlay names the biomes the server gives by index, a cave's in its own table.
#[test]
fn the_hosts_biomes_are_named_from_the_worlds_settings() {
    let names = BiomeNames {
        surface: vec!["ns:a".to_owned(), "ns:b".to_owned()],
        caves: vec!["ns:c".to_owned()],
    };
    let sample = |surface, cave| {
        let mut metrics = ServerMetrics::default();
        (metrics.host_biomes.surface, metrics.host_biomes.cave) = (surface, cave);
        let sample = metrics_sample(&metrics, &names);
        (sample.biome, sample.cave_biome)
    };
    let name = |name: &str| Some(name.to_owned());
    assert_eq!(sample(Some(1), Some(0)), (name("ns:b"), name("ns:c")));
    assert_eq!(sample(Some(0), None), (name("ns:a"), None));
    assert_eq!(sample(None, Some(9)), (None, None));
}
