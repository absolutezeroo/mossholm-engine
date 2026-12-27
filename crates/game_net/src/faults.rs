//! What a client sends that no honest one does, and that lightyear 0.31.0 neither refuses nor
//! counts: read or thrown away here every frame, and counted on the link ([`LinkFaults`]).
//!
//! Not all of it can be: what lightyear does not deliver, it tells nobody. A message that waits on
//! an ordered channel for one that never comes, and the fragments of a message never finished, stay
//! in the link's memory until it goes, uncounted (gate X1, ADR 0003).

use bevy::prelude::*;
use game_protocol::{CreaturesToClient, FarToClient, PreGameToClient, UiToClient, WorldToClient};
use lightyear::prelude::server::ClientOf;
use lightyear::prelude::server::input::InputSystems;
use lightyear::prelude::{
    Connected, MessageManager, MessageReceiver, MessageSystems, RemoteEvent, RemoteId,
    SenderMetadata, Transport,
};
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
/// - a message only the server sends ([`WorldToClient`], [`FarToClient`], [`PreGameToClient`],
///   [`UiToClient`], [`CreaturesToClient`]):
///   lightyear does not check the direction of a message, and warns at each frame's end about
///   those nobody read;
/// - a message on the channels the server replicates on, which are open both ways: replicon has no
///   place for it and panics (`ServerMessages::insert_received`), which loses the frame's other
///   messages;
/// - what lightyear says of itself (`SenderMetadata`), but the one an honest client sends as it
///   connects: lightyear keeps the entity each one names, for as long as the link is there.
///   `ProtocolCheck`, which only the server sends, on the same channel; on another one it costs a
///   comparison and is not counted (lightyear does not export its type).
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct LinkFaults {
    count: u32,
    /// The client's one message on lightyear's metadata channel came.
    introduced: bool,
}

impl LinkFaults {
    /// The faults since the last call.
    pub fn take(&mut self) -> u32 {
        std::mem::take(&mut self.count)
    }

    fn add(&mut self, faults: usize) {
        self.count = self
            .count
            .saturating_add(u32::try_from(faults).unwrap_or(u32::MAX));
    }
}

/// Server only, once lightyear's plugins are in.
pub(crate) fn plugin(app: &mut App) {
    app.register_required_components::<ClientOf, LinkFaults>()
        .add_observer(drop_library_messages)
        .add_observer(forget_misplaced_metadata)
        .add_systems(
            PreUpdate,
            // Both ask for the link's `Transport`: this one to empty it, the inputs' to send them on.
            drop_unread
                .after(MessageSystems::Receive)
                .before(InputSystems::ReceiveInputs),
        );
}

/// Throws away what a client sent on the server's replication channels, and on lightyear's metadata
/// channel: the server has no use for the entity an honest client names there (its own `Client`,
/// which no message of ours names). An observer, because lightyear re-exports nothing to order a
/// system by between the packets' reading and replicon's: this event is one of the commands of the
/// system that reads the packets, applied once it read every link's and before replicon's and the
/// messages', which are ordered after it.
fn drop_library_messages(
    received: On<'_, '_, PacketReceived>,
    channels: Res<'_, ReplicationChannels>,
    mut links: Query<'_, '_, (&mut Transport, &mut LinkFaults), With<ClientOf>>,
) {
    let Ok((mut transport, mut faults)) = links.get_mut(received.entity) else {
        return;
    };
    let mut dropped = |id| {
        transport.channel_receive_mut(id).map_or(0, |channel| {
            std::iter::from_fn(|| channel.read_message()).count()
        })
    };
    let replication: usize = channels.server_only.into_iter().map(&mut dropped).sum();
    let mut metadata = dropped(channels.metadata);
    if metadata > 0 && !faults.introduced {
        faults.introduced = true;
        metadata -= 1;
    }
    if replication + metadata > 0 {
        faults.add(replication + metadata);
    }
}

/// lightyear reads an event on whatever channel it comes: [`drop_library_messages`] lets none
/// through on its own, so one that gets here came on another, which no honest client does. The
/// entity it names is forgotten: one at most is left, whichever of lightyear's observer and this
/// one runs first.
fn forget_misplaced_metadata(
    received: On<'_, '_, RemoteEvent<SenderMetadata>>,
    mut links: Query<'_, '_, (&RemoteId, &mut LinkFaults, &mut MessageManager), With<ClientOf>>,
) {
    let link = links.iter_mut().find(|(id, ..)| id.0 == received.from);
    if let Some((_, mut faults, mut manager)) = link {
        manager.entity_mapper.clear();
        faults.add(1);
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
            Option<&mut MessageReceiver<UiToClient>>,
            Option<&mut MessageReceiver<CreaturesToClient>>,
        ),
        // lightyear reads no other link's messages.
        (With<ClientOf>, With<Connected>),
    >,
) {
    for (mut transport, mut faults, world, far, pre_game, ui, creatures) in &mut links {
        let left: usize = transport
            .channel_receives_mut()
            .map(|channel| std::iter::from_fn(|| channel.read_message()).count())
            .sum();
        let server_only = world.map_or(0, |mut receiver| receiver.receive().count())
            + far.map_or(0, |mut receiver| receiver.receive().count())
            + pre_game.map_or(0, |mut receiver| receiver.receive().count())
            + ui.map_or(0, |mut receiver| receiver.receive().count())
            + creatures.map_or(0, |mut receiver| receiver.receive().count());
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
