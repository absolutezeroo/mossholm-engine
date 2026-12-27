//! What a peer has not confirmed: the bytes of the bulk channels the networking library still
//! holds, and sends again, for its link, how far the numbers of its messages have run on, and the
//! replication's messages.

use std::collections::{HashMap, VecDeque};

use bevy::prelude::*;
use lightyear::link::LinkSystems;
use lightyear::prelude::{Linked, MessageSystems, Transport};
use lightyear::transport::channel::ChannelKind;
use lightyear::transport::packet::message::MessageId;
use lightyear::transport::plugin::TransportSystems;

use crate::protocol::{CreatureChannel, FarChannel, PreGameChannel, WorldChannel};
use crate::replication::ReplicationChannels;

/// Server, on a link entity: the bytes of [`WorldChannel`], [`FarChannel`] and [`CreatureChannel`] sent to the peer
/// whose packets it has not acknowledged, those of the pre-game channel apart
/// ([`Self::pre_game`]), and how many of the replication's messages
/// ([`Self::updates`]). lightyear keeps every reliable message until then,
/// without a limit, and sends it again each resend delay. A peer cannot lower this number
/// without lightyear freeing the messages: unlike a `ChunkAck`, which is a message of the game,
/// it is what the server's memory holds.
///
/// Counted from the moment the component is on the link. Its owner gives the link up at
/// [`MAX_UNCONFIRMED_SPAN`] or [`MAX_UNCONFIRMED_UPDATES`], whatever the bytes.
#[derive(Component, Default, Debug)]
pub struct UnconfirmedBytes {
    channels: HashMap<ChannelKind, Held>,
    total: u64,
    /// The pre-game channel, apart: the server's files and its registry, sent before a player
    /// exists, take no part of the chunks' share.
    pre_game: Held,
    pre_game_bytes: u64,
    /// The replication's reliable channel, apart: its messages are counted, not weighed.
    updates: Held,
    /// The last number seen on it.
    newest_update: Option<MessageId>,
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

/// The largest [`UnconfirmedBytes::updates`] a link may reach. The server sends at most one such
/// message per tick, and only when something appears, disappears or gains a component for the
/// peer: at least 34 seconds of them at 30 ticks per second. An honest peer confirms what it
/// receives at each of its frames; one that confirms the rest and not these would have all of them
/// sent again at each resend delay.
pub const MAX_UNCONFIRMED_UPDATES: usize = 1 << 10;

/// What a channel holds for the peer.
#[derive(Default, Debug)]
struct Held {
    /// The size of each message, by the number lightyear gave it.
    sizes: HashMap<MessageId, u64>,
    /// The numbers given since the oldest message held, that one first.
    since_oldest: VecDeque<MessageId>,
}

impl Held {
    /// Returns the size of the message this one replaces, 0 for none.
    fn sent(&mut self, id: MessageId, bytes: u64) -> u64 {
        self.since_oldest.push_back(id);
        self.sizes.insert(id, bytes).unwrap_or(0)
    }

    /// Returns the size of the message confirmed, 0 when it is not held.
    fn confirmed(&mut self, id: MessageId) -> u64 {
        let Some(bytes) = self.sizes.remove(&id) else {
            return 0;
        };
        while self
            .since_oldest
            .front()
            .is_some_and(|oldest| !self.sizes.contains_key(oldest))
        {
            self.since_oldest.pop_front();
        }
        bytes
    }
}

impl UnconfirmedBytes {
    pub fn total(&self) -> u64 {
        self.total
    }

    /// The bytes of [`PreGameChannel`] the peer has not confirmed: not part of [`Self::total`].
    pub fn pre_game(&self) -> u64 {
        self.pre_game_bytes
    }

    /// How many messages a channel has sent since the oldest one the peer has not confirmed, that
    /// one included (the largest of our channels), 0 when it confirmed everything. Not how many
    /// it holds: a peer that confirms all but one lets the numbers run on to that one as well.
    pub fn span(&self) -> usize {
        self.channels
            .values()
            .map(|held| held.since_oldest.len())
            .max()
            .unwrap_or(0)
    }

    /// How many messages the replication has sent on its reliable channel since the oldest one the
    /// peer has not confirmed, that one included; 0 when it confirmed everything.
    pub fn updates(&self) -> usize {
        self.updates.since_oldest.len()
    }

    fn sent(&mut self, channel: ChannelKind, id: MessageId, bytes: usize) {
        let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
        if channel == ChannelKind::of::<PreGameChannel>() {
            let replaced = self.pre_game.sent(id, bytes);
            self.pre_game_bytes =
                (self.pre_game_bytes.saturating_sub(replaced)).saturating_add(bytes);
            return;
        }
        // Replaced: never while the span is bounded; lightyear forgets the first one too.
        let replaced = self.channels.entry(channel).or_default().sent(id, bytes);
        self.total = self.total.saturating_sub(replaced).saturating_add(bytes);
    }

    fn confirmed(&mut self, channel: ChannelKind, id: MessageId) {
        if channel == ChannelKind::of::<PreGameChannel>() {
            let bytes = self.pre_game.confirmed(id);
            self.pre_game_bytes = self.pre_game_bytes.saturating_sub(bytes);
            return;
        }
        if let Some(held) = self.channels.get_mut(&channel) {
            self.total = self.total.saturating_sub(held.confirmed(id));
        }
    }

    /// The numbers lightyear put in this frame's packets on the replication's reliable channel, in
    /// any order, those sent again and those of several fragments among them. It gives the numbers
    /// one after the other: up to a new one, every number is a message.
    fn updates_sent(&mut self, ids: &[MessageId]) {
        for &id in ids {
            let newest = *self
                .newest_update
                .get_or_insert(MessageId(id.0.wrapping_sub(1)));
            let ahead = id.0.wrapping_sub(newest.0);
            if usize::from(ahead) >= MAX_UNCONFIRMED_SPAN {
                // Sent before, and sent again.
                continue;
            }
            for next in 1..=ahead {
                self.updates.sent(MessageId(newest.0.wrapping_add(next)), 0);
            }
            self.newest_update = Some(id);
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
    )
    .add_systems(
        PostUpdate,
        count_updates
            .after(TransportSystems::Send)
            .before(LinkSystems::Send),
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
        ChannelKind::of::<CreatureChannel>(),
        ChannelKind::of::<PreGameChannel>(),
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

/// Follows the replication's reliable channel. Its messages reach the transport between
/// [`count_unconfirmed`] and lightyear's sending, in a system nothing public orders ours after: so
/// they are counted by the numbers lightyear just sent, which it tells without the sizes.
fn count_updates(
    channels: Res<'_, ReplicationChannels>,
    mut links: Query<'_, '_, (&Transport, &mut UnconfirmedBytes), With<Linked>>,
) {
    for (transport, mut unconfirmed) in &mut links {
        let Some(channel) = transport.channel_send(channels.updates) else {
            continue;
        };
        for &id in channel.message_acks() {
            unconfirmed.updates.confirmed(id);
        }
        if !channel.messages_sent().is_empty() {
            unconfirmed.updates_sent(channel.messages_sent());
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

    /// What goes before a player exists takes nothing of the chunks' share.
    #[test]
    fn the_pre_game_channel_is_counted_apart() {
        let channel = ChannelKind::of::<PreGameChannel>();
        let mut unconfirmed = UnconfirmedBytes::default();
        unconfirmed.sent(channel, MessageId(1), 100);
        unconfirmed.sent(channel, MessageId(1), 100);
        assert_eq!((unconfirmed.pre_game(), unconfirmed.total()), (100, 0));
        unconfirmed.confirmed(channel, MessageId(1));
        assert_eq!((unconfirmed.pre_game(), unconfirmed.total()), (0, 0));
    }

    /// The replication's messages are told by number, each time they are sent: counted once,
    /// whatever their order in the frame, across the last number, until confirmed.
    #[test]
    fn a_replication_message_counts_once_until_it_is_confirmed() {
        let ids = |ids: &[u16]| ids.iter().map(|&id| MessageId(id)).collect::<Vec<_>>();
        let mut unconfirmed = UnconfirmedBytes::default();
        unconfirmed.updates_sent(&ids(&[u16::MAX - 1]));
        assert_eq!(unconfirmed.updates(), 1);
        // Two new ones, the older after the newer, and the first sent again in two fragments.
        unconfirmed.updates_sent(&ids(&[0, u16::MAX, u16::MAX - 1, u16::MAX - 1]));
        assert_eq!(unconfirmed.updates(), 3);
        unconfirmed.updates.confirmed(MessageId(u16::MAX));
        assert_eq!(unconfirmed.updates(), 3, "the oldest is still held");
        unconfirmed.updates.confirmed(MessageId(u16::MAX - 1));
        assert_eq!(unconfirmed.updates(), 1);
        unconfirmed.updates.confirmed(MessageId(0));
        unconfirmed.updates_sent(&ids(&[1]));
        assert_eq!(unconfirmed.updates(), 1);
        // Neither the bytes nor the numbers of our channels.
        assert_eq!((unconfirmed.total(), unconfirmed.span()), (0, 0));
    }
}
