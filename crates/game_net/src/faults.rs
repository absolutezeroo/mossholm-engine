//! What a client sends that no honest one does, and that lightyear 0.31.0 neither refuses nor
//! counts: read or thrown away here every frame, and counted on the link ([`LinkFaults`]).

use bevy::prelude::*;
use game_protocol::{FarToClient, PreGameToClient, WorldToClient};
use lightyear::prelude::server::ClientOf;
use lightyear::prelude::{Connected, MessageReceiver, MessageSystems, Transport};
use lightyear::transport::plugin::PacketReceived;

use crate::replication::ReplicationChannels;

/// Server, on a client's link entity: the faults of its peer since they were last taken
/// ([`Self::take`]). An honest client makes none; what to do with one that does is its reader's
/// choice (`game_server` counts them with the messages sent out of turn, and refuses the link).
///
/// Counted, once each:
/// - a frame in which lightyear left messages unread. Its reader (`MessagePlugin::recv`) stops at
///   the first message it cannot decode and goes on in the next frame, so what the peer sends
///   behind would pile up without a limit: it is thrown away. A single unreadable message with
///   nothing behind it leaves no trace but lightyear's log line;
/// - a message only the server sends ([`WorldToClient`], [`FarToClient`], [`PreGameToClient`]):
///   lightyear does not check the direction of a message, and warns at each frame's end about
///   those nobody read;
/// - a message on the channels the server replicates on, which are open both ways: replicon has no
///   place for it and panics (`ServerMessages::insert_received`), which loses the frame's other
///   messages.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct LinkFaults(u32);

impl LinkFaults {
    /// The faults since the last call.
    pub fn take(&mut self) -> u32 {
        std::mem::take(&mut self.0)
    }

    fn add(&mut self, faults: usize) {
        self.0 = self
            .0
            .saturating_add(u32::try_from(faults).unwrap_or(u32::MAX));
    }
}

/// Server only, once lightyear's plugins are in.
pub(crate) fn plugin(app: &mut App) {
    app.register_required_components::<ClientOf, LinkFaults>()
        .add_observer(drop_replication)
        .add_systems(PreUpdate, drop_unread.after(MessageSystems::Receive));
}

/// Throws away what a client sent on the server's replication channels. An observer, because
/// lightyear re-exports nothing to order a system by between the packets' reading and replicon's:
/// this event is one of the commands of the system that reads the packets, applied once it read
/// every link's and before replicon's, which is ordered after it.
fn drop_replication(
    received: On<'_, '_, PacketReceived>,
    channels: Res<'_, ReplicationChannels>,
    mut links: Query<'_, '_, (&mut Transport, &mut LinkFaults), With<ClientOf>>,
) {
    let Ok((mut transport, mut faults)) = links.get_mut(received.entity) else {
        return;
    };
    for id in channels.server_only {
        let Some(channel) = transport.channel_receive_mut(id) else {
            continue;
        };
        let dropped = std::iter::from_fn(|| channel.read_message()).count();
        if dropped > 0 {
            faults.add(dropped);
        }
    }
}

/// Throws away what lightyear left in a connected link's channels, and the messages only a
/// server sends.
fn drop_unread(
    mut links: Query<
        '_,
        '_,
        (
            &mut Transport,
            &mut LinkFaults,
            // lightyear adds a receiver with the first message of its type.
            Option<&mut MessageReceiver<WorldToClient>>,
            Option<&mut MessageReceiver<FarToClient>>,
            Option<&mut MessageReceiver<PreGameToClient>>,
        ),
        // lightyear reads no other link's messages.
        (With<ClientOf>, With<Connected>),
    >,
) {
    for (mut transport, mut faults, world, far, pre_game) in &mut links {
        let left: usize = transport
            .channel_receives_mut()
            .map(|channel| std::iter::from_fn(|| channel.read_message()).count())
            .sum();
        let server_only = world.map_or(0, |mut receiver| receiver.receive().count())
            + far.map_or(0, |mut receiver| receiver.receive().count())
            + pre_game.map_or(0, |mut receiver| receiver.receive().count());
        let made = usize::from(left > 0) + server_only;
        if made > 0 {
            debug!(
                left,
                server_only, "a client's messages thrown away: unreadable, or only a server's"
            );
            faults.add(made);
        }
    }
}
