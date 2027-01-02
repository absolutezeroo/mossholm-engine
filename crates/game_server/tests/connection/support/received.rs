//! What the client received on the world and far channels.

use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::*;
use game_net::IntentChannel;
use game_protocol::{
    ClientIntent, CreatureEvent, CreaturesToClient, EnterRealm, FarToClient, UiToClient,
    WorldToClient,
};
use game_voxel::{ChunkPos, SurfaceTile, far::TileKey};
use lightyear::prelude::{MessageReceiver, MessageSender};

/// World messages received by the client so far.
#[derive(Resource, Default)]
pub(crate) struct Received {
    pub(crate) messages: Vec<WorldToClient>,
    /// Messages of the UI channel received so far, in order.
    pub(crate) ui: Vec<UiToClient>,
    /// The chunks the client holds: received and not unloaded since.
    pub(crate) held: BTreeSet<ChunkPos>,
    /// `ChunkData` messages received.
    pub(crate) chunk_data: usize,
    /// `ChunkUnload` messages received.
    pub(crate) unloads: usize,
    /// Acknowledge the chunks of each frame, as the real client does.
    pub(crate) auto_ack: bool,
    /// A modified client: every frame, acknowledge this many chunks, received or not.
    pub(crate) flood_ack: Option<u16>,
    /// A modified client: it never says that it forgot the land of the realm its player left.
    pub(crate) keeps_lands: bool,
}

impl Received {
    /// The realms it was told its player is in, in order.
    pub(crate) fn realms(&self) -> Vec<&EnterRealm> {
        (self.messages.iter())
            .filter_map(|message| match message {
                WorldToClient::EnterRealm(told) => Some(told),
                _ => None,
            })
            .collect()
    }

    /// Keeps `message`, counted as it arrives (never by scanning the history again).
    pub(crate) fn record(&mut self, message: WorldToClient) {
        match &message {
            WorldToClient::ChunkData { pos, .. } => {
                self.held.insert(*pos);
                self.chunk_data += 1;
            }
            WorldToClient::ChunkUnload { pos } => {
                self.held.remove(pos);
                self.unloads += 1;
            }
            _ => {}
        }
        self.messages.push(message);
    }
}

/// lightyear clears unread messages in `Last`: read them during the frame.
pub(crate) fn drain_world_messages(
    mut receivers: Query<
        '_,
        '_,
        (
            &mut MessageReceiver<WorldToClient>,
            &mut MessageReceiver<UiToClient>,
            &mut MessageSender<ClientIntent>,
        ),
    >,
    mut received: ResMut<'_, Received>,
) {
    for (mut receiver, mut ui, mut sender) in &mut receivers {
        received.ui.extend(ui.receive());
        let mut before = received.chunk_data;
        for message in receiver.receive() {
            // It holds nothing of the land it leaves, and owes no answer for it.
            if let WorldToClient::EnterRealm(EnterRealm { epoch, .. }) = message {
                received.held.clear();
                before = received.chunk_data;
                if !received.keeps_lands {
                    sender.send::<IntentChannel>(ClientIntent::RealmEntered { epoch });
                }
            }
            received.record(message);
        }
        let count = u16::try_from(received.chunk_data - before).unwrap();
        if received.auto_ack && count > 0 {
            sender.send::<IntentChannel>(ClientIntent::ChunkAck { count });
        }
        if let Some(count) = received.flood_ack {
            sender.send::<IntentChannel>(ClientIntent::ChunkAck { count });
        }
    }
}

/// Client: what it was told of the creatures, in order (ADR 0096), and the marks of the lands it was shown, each with how
/// many events came before it.
#[derive(Resource, Default)]
pub(crate) struct CreaturesReceived(pub(crate) Vec<CreatureEvent>, pub(crate) Vec<(u32, usize)>);

/// lightyear clears unread messages in `Last`: read them during the frame.
pub(crate) fn drain_creatures(
    mut receivers: Query<'_, '_, &mut MessageReceiver<CreaturesToClient>>,
    mut told: ResMut<'_, CreaturesReceived>,
) {
    for mut receiver in &mut receivers {
        for message in receiver.receive() {
            match message {
                CreaturesToClient::Events { events } => {
                    told.0.extend_from_slice(events.as_slice());
                }
                CreaturesToClient::Takes { .. } => {}
                CreaturesToClient::EnterRealm { epoch } => {
                    let before = told.0.len();
                    told.1.push((epoch, before));
                }
            }
        }
    }
}

/// Client: the far view's messages received, and the tiles it holds (decoded), as the real
/// client keeps them.
#[derive(Resource, Default)]
pub(crate) struct FarReceived {
    pub(crate) messages: Vec<FarToClient>,
    /// Each tile held: the revision received and the tile.
    pub(crate) held: BTreeMap<TileKey, (u32, SurfaceTile)>,
    /// Acknowledge the tiles of each frame, as the real client does.
    pub(crate) auto_ack: bool,
    /// A modified client: every frame, acknowledge this many tiles, received or not.
    pub(crate) flood_ack: Option<u16>,
}

/// lightyear clears unread messages in `Last`: read them during the frame.
pub(crate) fn drain_far_messages(
    mut receivers: Query<
        '_,
        '_,
        (
            &mut MessageReceiver<FarToClient>,
            &mut MessageSender<ClientIntent>,
        ),
    >,
    mut far: ResMut<'_, FarReceived>,
) {
    for (mut receiver, mut sender) in &mut receivers {
        let mut tiles = 0_u16;
        for message in receiver.receive() {
            match &message {
                FarToClient::Tile {
                    key,
                    revision,
                    payload,
                } => {
                    let tile = SurfaceTile::decode_compressed(payload.as_bytes()).unwrap();
                    far.held.insert(key.key(), (*revision, tile));
                    tiles += 1;
                }
                FarToClient::TileUnload { key } => {
                    far.held.remove(&key.key());
                }
                FarToClient::FarView { .. } => {}
                // Nothing of a land comes after the mark of the next.
                FarToClient::EnterRealm { .. } => far.held.clear(),
            }
            far.messages.push(message);
        }
        if far.auto_ack && tiles > 0 {
            sender.send::<IntentChannel>(ClientIntent::TileAck { count: tiles });
        }
        if let Some(count) = far.flood_ack {
            sender.send::<IntentChannel>(ClientIntent::TileAck { count });
        }
    }
}
