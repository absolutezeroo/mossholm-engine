//! How many bytes of the bulk channels a peer has not confirmed: what the networking library
//! still holds, and sends again, for its link.

use std::collections::HashMap;

use bevy::prelude::*;
use lightyear::prelude::{Linked, MessageSystems, Transport};
use lightyear::transport::channel::ChannelKind;
use lightyear::transport::packet::message::MessageId;
use lightyear::transport::plugin::TransportSystems;

use crate::protocol::{FarChannel, WorldChannel};

/// Server, on a link entity: the bytes of [`WorldChannel`] and [`FarChannel`] sent to the peer
/// whose packets it has not acknowledged. lightyear keeps every reliable message until then,
/// without a limit, and sends it again each resend delay. A peer cannot lower this number
/// without lightyear freeing the messages: unlike a `ChunkAck`, which is a message of the game,
/// it is what the server's memory holds.
///
/// Counted from the moment the component is on the link. Bounded with the messages themselves:
/// a channel numbers them on 16 bits, so it holds 65,536 at most.
#[derive(Component, Default, Debug)]
pub struct UnconfirmedBytes {
    /// The size of each message held, by its channel and the number lightyear gave it.
    messages: HashMap<(ChannelKind, MessageId), u64>,
    total: u64,
}

impl UnconfirmedBytes {
    pub fn total(&self) -> u64 {
        self.total
    }

    fn sent(&mut self, message: (ChannelKind, MessageId), bytes: usize) {
        let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
        // A number used again while its first message is held: lightyear replaces it too.
        let replaced = self.messages.insert(message, bytes).unwrap_or(0);
        self.total = self.total.saturating_sub(replaced).saturating_add(bytes);
    }

    fn confirmed(&mut self, message: (ChannelKind, MessageId)) {
        if let Some(bytes) = self.messages.remove(&message) {
            self.total = self.total.saturating_sub(bytes);
        }
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.add_systems(
        PostUpdate,
        count_unconfirmed
            .after(MessageSystems::Send)
            .before(TransportSystems::Send)
            // Whoever else puts messages in a transport meanwhile: each channel keeps their
            // order whether they are read here or by lightyear just after.
            .ambiguous_with_all(),
    );
}

/// Takes the frame's acknowledgements off each link's count, then hands the frame's new
/// messages of our channels to lightyear itself, which gives each its number (what lightyear
/// does with them a moment later, without telling it to anybody: 0.31.0 keeps what a reliable
/// channel holds private). The other channels' messages go back where they were, in order.
fn count_unconfirmed(
    mut links: Query<'_, '_, (&mut Transport, &mut UnconfirmedBytes), With<Linked>>,
) {
    let ours = [
        ChannelKind::of::<WorldChannel>(),
        ChannelKind::of::<FarChannel>(),
    ];
    for (mut transport, mut unconfirmed) in &mut links {
        for kind in ours {
            let Some(channel) = transport.channel_send(kind) else {
                continue;
            };
            for &id in channel.message_acks() {
                unconfirmed.confirmed((kind, id));
            }
        }
        // As many as there are now: what is put back is not read again.
        for _ in 0..transport.recv_channel.len() {
            let Ok((kind, bytes, priority)) = transport.recv_channel.try_recv() else {
                break;
            };
            let len = bytes.len();
            let handed = if ours.contains(&kind) {
                transport.send_mut_erased(kind, bytes, priority)
            } else {
                transport.send_erased(kind, bytes, priority).map(|()| None)
            };
            match handed {
                Ok(Some(id)) => unconfirmed.sent((kind, id), len),
                Ok(None) => {}
                // Never expected: the transport holds both ends, and our channels.
                Err(error) => error!(?error, "a message could not be handed to its channel"),
            }
        }
    }
}
