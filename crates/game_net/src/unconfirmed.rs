//! What of the bulk channels a peer has not confirmed: the bytes the networking library still
//! holds, and sends again, for its link, and how far the numbers of its messages have run on.

use std::collections::{HashMap, VecDeque};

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
/// Counted from the moment the component is on the link. Its owner gives the link up at
/// [`MAX_UNCONFIRMED_SPAN`], whatever the bytes.
#[derive(Component, Default, Debug)]
pub struct UnconfirmedBytes {
    channels: HashMap<ChannelKind, Held>,
    total: u64,
}

/// The largest [`UnconfirmedBytes::span`] a link may reach: half of the 65,536 numbers a channel
/// has for its messages. What lightyear 0.31.0 does past it (read in its source):
/// - its receiver takes a message more than half the numbers ahead of the one it waits for for an
///   old one, and drops it (`ChannelReceive`, `ReliableOrdered`): the peer waits for ever;
/// - a number given again while its first message is held replaces that message without a word
///   (`ReliableSendState::buffer_send`). An acknowledgement of the first one then falls on the
///   second, and when only one of them was sent in fragments, an assertion of `receive_ack`
///   stops the whole server.
pub const MAX_UNCONFIRMED_SPAN: usize = 1 << 15;

/// What a channel holds for the peer.
#[derive(Default, Debug)]
struct Held {
    /// The size of each message, by the number lightyear gave it.
    sizes: HashMap<MessageId, u64>,
    /// The numbers given since the oldest message held, that one first.
    since_oldest: VecDeque<MessageId>,
}

impl UnconfirmedBytes {
    pub fn total(&self) -> u64 {
        self.total
    }

    /// How many messages a channel has sent since the oldest one the peer has not confirmed, that
    /// one included (the larger of our two channels), 0 when it confirmed everything. Not how many
    /// it holds: a peer that confirms all but one lets the numbers run on to that one as well.
    pub fn span(&self) -> usize {
        self.channels
            .values()
            .map(|held| held.since_oldest.len())
            .max()
            .unwrap_or(0)
    }

    fn sent(&mut self, channel: ChannelKind, id: MessageId, bytes: usize) {
        let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
        let held = self.channels.entry(channel).or_default();
        // Replaced: never while the span is bounded; lightyear forgets the first one too.
        let replaced = held.sizes.insert(id, bytes).unwrap_or(0);
        held.since_oldest.push_back(id);
        self.total = self.total.saturating_sub(replaced).saturating_add(bytes);
    }

    fn confirmed(&mut self, channel: ChannelKind, id: MessageId) {
        let Some(held) = self.channels.get_mut(&channel) else {
            return;
        };
        let Some(bytes) = held.sizes.remove(&id) else {
            return;
        };
        self.total = self.total.saturating_sub(bytes);
        while held
            .since_oldest
            .front()
            .is_some_and(|oldest| !held.sizes.contains_key(oldest))
        {
            held.since_oldest.pop_front();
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
                unconfirmed.confirmed(kind, id);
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
                Ok(Some(id)) => unconfirmed.sent(kind, id, len),
                Ok(None) => {}
                // Never expected: the transport holds both ends, and our channels.
                Err(error) => error!(?error, "a message could not be handed to its channel"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A peer that confirms everything but one old message: a few bytes and one message are held,
    /// and the channel's numbers run on all the same, to come round to the one still held.
    #[test]
    fn one_message_never_confirmed_is_seen_however_many_are() {
        let world = ChannelKind::of::<WorldChannel>();
        let far = ChannelKind::of::<FarChannel>();
        let mut unconfirmed = UnconfirmedBytes::default();
        assert_eq!((unconfirmed.total(), unconfirmed.span()), (0, 0));
        // From near the last number: they come round.
        let first = MessageId(u16::MAX - 2);
        unconfirmed.sent(world, first, 5);
        for n in 1..=1_000 {
            let id = MessageId(first.0.wrapping_add(n));
            unconfirmed.sent(world, id, 7);
            unconfirmed.confirmed(world, id);
        }
        assert_eq!((unconfirmed.total(), unconfirmed.span()), (5, 1_001));
        // Each channel has its own numbers: the same one on the other is another message.
        unconfirmed.sent(far, first, 11);
        unconfirmed.confirmed(far, first);
        assert_eq!((unconfirmed.total(), unconfirmed.span()), (5, 1_001));
        unconfirmed.confirmed(world, first);
        unconfirmed.confirmed(world, first);
        assert_eq!((unconfirmed.total(), unconfirmed.span()), (0, 0));
    }
}
