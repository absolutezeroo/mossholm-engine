//! A link's end: a disconnect, and a stopping server.

use std::io;
use std::sync::{Arc, Mutex};

use bevy::log::tracing_subscriber::{EnvFilter, fmt, util::SubscriberInitExt as _};
use bevy::prelude::World;
use lightyear::prelude::client::Disconnect;
use lightyear::prelude::server::Stopped;

use crate::support::{Net, send_break, server_block};

#[test]
fn disconnect_despawns_the_player() {
    let mut net = Net::new();
    net.own_player();
    assert_eq!(net.server_players().len(), 1);
    let entity = net.client_entity;
    net.client.world_mut().trigger(Disconnect { entity });
    net.step_until(|net| net.server_players().is_empty());
    assert!(
        net.server.world().get_entity(net.link).is_err(),
        "the link is gone too"
    );
}

/// Step S4b-7b: a stopping server triggers lightyear's `Stop` inside a frame, so its client
/// is told by the disconnect packets themselves (the harness keeps the channel to the client
/// open, as UDP would) within a few frames, not by netcode's 3 s timeout; and while stopping,
/// an edit is not applied (the world being saved stops changing). A `Stop` triggered between
/// frames would despawn the link before the packets leave, and this test would time out.
#[test]
fn a_stopping_server_tells_its_clients_and_applies_no_more_edits() {
    use game_voxel::{BlockId, BlockPos};
    use lightyear::prelude::client::{Disconnected, DisconnectedReason};

    let mut net = Net::new();
    net.own_player();
    let (_, feet) = net.server_players()[0];
    let below = feet.0.block();
    // Control: while running, breaking the block under the feet is applied.
    let first = BlockPos::new(below.x, below.y - 1, below.z);
    assert_ne!(server_block(&net, first), Some(BlockId::AIR));
    send_break(&mut net, 0, first);
    net.step_until(|net| server_block(net, first) == Some(BlockId::AIR));
    // Past the edit cooldown and the rate limiter: only `Stopping` can refuse the next one.
    net.steps(30);
    // Stopping: the next one, sent in the same frame, is not.
    let second = BlockPos::new(first.x, first.y - 1, first.z);
    let before = server_block(&net, second);
    assert_ne!(before, Some(BlockId::AIR));
    net.server.insert_resource(game_server::Stopping);
    send_break(&mut net, 1, second);
    let mut frames = 0;
    let mut reason = None;
    net.step_until(|net| {
        frames += 1;
        reason = net
            .client
            .world()
            .get::<Disconnected>(net.client_entity)
            .map(|disconnected| disconnected.reason.clone());
        reason.is_some()
    });
    assert!(
        matches!(reason, Some(DisconnectedReason::ByPeer(_))),
        "{reason:?}"
    );
    // A few frames at 30 Hz, far below the 3 s (90 frames) timeout.
    assert!(frames <= 5, "told after {frames} frames");
    assert_eq!(
        server_block(&net, second),
        before,
        "an edit applied while stopping"
    );
    assert!(
        net.server_players().is_empty(),
        "the player went with its link"
    );
}

/// What the process logged, shared with the test.
#[derive(Clone, Default)]
struct Logged(Arc<Mutex<Vec<u8>>>);

impl Logged {
    /// The commands that found their entity already despawned, so far.
    fn lost_commands(&self) -> usize {
        let bytes = self.0.lock().unwrap();
        String::from_utf8_lossy(&bytes)
            .matches("Encountered an error in command")
            .count()
    }
}

impl io::Write for Logged {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A server that stops while a client is still there despawns its link once. lightyear 0.31.0
/// despawned it at the end of the stopping frame and again in the next one: Bevy warned, and
/// with `RUST_BACKTRACE` set, writing that warning's backtrace took longer than the final save
/// may last.
#[test]
fn a_stopping_server_despawns_a_connected_link_once() {
    let logged = Logged::default();
    let writer = logged.clone();
    // For the whole process, not this thread: a command is applied on any thread.
    fmt()
        .with_env_filter(EnvFilter::new("warn"))
        .with_writer(move || writer.clone())
        .finish()
        .init();
    // Control: a command on a despawned entity is seen.
    let mut world = World::new();
    let gone = world.spawn_empty().id();
    world.commands().entity(gone).despawn();
    world.commands().entity(gone).despawn();
    world.flush();
    assert_eq!(logged.lost_commands(), 1);

    let mut net = Net::new();
    net.own_player();
    net.server.insert_resource(game_server::Stopping);
    // The two stopping frames of `game_server::run`; the client says nothing meanwhile.
    net.server_step();
    assert!(
        net.server.world().get_entity(net.link).is_err(),
        "the link goes in the first stopping frame"
    );
    net.server_step();
    let mut stopped = net.server.world_mut().query::<&Stopped>();
    assert_eq!(stopped.iter(net.server.world()).count(), 1);
    assert_eq!(logged.lost_commands(), 1, "the link was despawned twice");
}
