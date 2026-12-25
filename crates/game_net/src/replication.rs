//! The channels lightyear replicates on, found by their names: lightyear re-exports neither their
//! types nor the map it keeps of them, and a dependency on its replication crate would be a second
//! version to keep in step.

use bevy::prelude::*;
use lightyear::prelude::ChannelRegistry;
use lightyear::transport::channel::registry::{ChannelId, ChannelKind};

/// The server's replication channels, looked up once at start-up.
#[derive(Resource, Clone, Copy, Debug)]
pub(crate) struct ReplicationChannels {
    /// Reliable and ordered: what appears, disappears, or gains or loses a component.
    pub(crate) updates: ChannelKind,
    /// The channels only the server sends on: the updates, and the values that change.
    pub(crate) server_only: [ChannelId; 2],
    /// What lightyear says of itself as a link comes up, on both sides (`SenderMetadata`; its
    /// `ProtocolCheck`, from the server only).
    pub(crate) metadata: ChannelId,
}

impl ReplicationChannels {
    /// `None` when lightyear registers no channel of these names (another version of it).
    pub(crate) fn find(channels: &ChannelRegistry) -> Option<Self> {
        let named = |name: &str| {
            (0..=ChannelId::MAX)
                .map_while(|id| channels.get_kind_from_net_id(id).map(|&kind| (kind, id)))
                .find(|(kind, _)| channels.get_name_from_kind(kind).ends_with(name))
        };
        let (updates, updates_id) = named("::RepliconUpdatesChannel")?;
        let (_, mutations_id) = named("::RepliconMutationsChannel")?;
        let (_, metadata) = named("::MetadataChannel")?;
        Some(Self {
            updates,
            server_only: [updates_id, mutations_id],
            metadata,
        })
    }
}
