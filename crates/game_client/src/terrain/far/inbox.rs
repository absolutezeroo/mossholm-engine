//! The far messages the server pushes (ADR 0046) into [`FarTiles`]: every `FarToClient`
//! lightyear received is moved into the [`FarInbox`] the same frame (it drops unread ones in
//! `Last`), then applied strictly in order under `FarViewSettings::inbox_budget_ms`, at least
//! one a frame, stopping between messages only.
//!
//! A tile is decoded (`SurfaceTile::decode_compressed`, bounded) and its blocks checked against
//! the installed registry (the server's, ADR 0012): a tile that fails either is dropped with a
//! `debug` line and counted ([`FarTiles::dropped`]), never a panic nor a disconnection (a far
//! tile is only a picture: the chunks keep their stricter rule). Every tile applied, valid or
//! not, is acknowledged: one `ClientIntent::TileAck` per link and frame with their count, so the
//! server's tile window never leaks a slot and each tile is acknowledged exactly once whatever
//! the queueing. Never acknowledge on receipt.
//!
//! Once the player is in another realm (ADR 0109), the tiles of the one left still come, until the mark that says what
//! follows is of the new one: nothing is done of them, and they are not acknowledged, the server having begun another
//! count.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use game_net::IntentChannel;
use game_protocol::{ClientIntent, FarToClient};
use game_sim::Blocks;
use game_voxel::{BlockId, BlockRegistry, SurfaceTile, far::TileDecodeError};
use lightyear::prelude::{MessageReceiver, MessageSender};

use super::tiles::FarTiles;
use super::{FarMessages, FarViewSettings, GrantedFarView};
use crate::session::land::{Marked, ShownRealm, forget_with_land};

pub fn plugin(app: &mut App) {
    // `net::far_view` resets the answer with the session.
    app.init_resource::<FarInbox>()
        .init_resource::<ShownRealm>()
        .init_resource::<GrantedFarView>()
        .add_systems(
            Update,
            (
                // Only in a session: a message read while leaving would wait through the title
                // and be applied in the next session (review of L6); lightyear drops unread
                // ones in `Last`.
                receive_far_messages.run_if(in_state(crate::app_state::AppState::Session)),
                // Not before the handshake installs the registry the tiles are checked against.
                apply_far_messages.run_if(resource_exists::<Blocks>),
            )
                .chain()
                .in_set(FarMessages)
                .in_set(crate::schedule::ClientSet::Receive),
        );
    // Its messages stay: the mark is among them.
    forget_with_land(app, |inbox: &mut FarInbox| inbox.overflow_acks.clear());
}

/// Far messages received and not applied yet, with the link each came from (for its ack),
/// and the bounds a server cannot push past (review of L6: a hostile server ignoring the ack
/// window could otherwise grow the queue and the tiles held without end): past
/// `max_queued` messages a received one is dropped, past `max_held` tiles a new key is; both
/// counted, and a dropped tile is still acknowledged (the server's window never leaks).
#[derive(Resource, Debug)]
pub struct FarInbox {
    queue: VecDeque<(Entity, FarToClient)>,
    /// Tiles dropped on arrival, per link, acknowledged with the next applied ones.
    overflow_acks: Vec<(Entity, usize)>,
    max_queued: usize,
    max_held: usize,
    /// Messages dropped because the queue was full.
    pub overflowed: usize,
}

impl Default for FarInbox {
    fn default() -> Self {
        let settings = FarViewSettings::default();
        Self {
            queue: VecDeque::new(),
            overflow_acks: Vec::new(),
            max_queued: settings.max_inbox,
            max_held: settings.max_tiles_held,
            overflowed: 0,
        }
    }
}

/// Why a received tile is not used.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum TileError {
    #[error("invalid tile: {0}")]
    Decode(#[from] TileDecodeError),
    #[error("block id {} is not in the client's registry", .0.0)]
    UnknownBlock(BlockId),
}

/// The tile `payload` holds, when it decodes and names only blocks of `registry` (two a
/// sample, 1,024 samples: checked one by one, cheaper than the decoding).
pub fn decode_tile(payload: &[u8], registry: &BlockRegistry) -> Result<SurfaceTile, TileError> {
    let tile = SurfaceTile::decode_compressed(payload)?;
    let unknown = tile.blocks().find(|&block| !registry.contains(block));
    match unknown {
        Some(block) => Err(TileError::UnknownBlock(block)),
        None => Ok(tile),
    }
}

/// What one frame of [`FarInbox::apply`] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct FarApplied {
    /// Messages applied.
    pub applied: usize,
    /// Tiles applied (valid or not) per link: what this frame acknowledges.
    pub acks: Vec<(Entity, usize)>,
    /// Tiles refused.
    pub dropped: usize,
    /// Slice entities of the tiles unloaded, to despawn.
    pub despawn: Vec<Entity>,
    /// The last far view the server granted in these messages.
    pub granted: Option<u8>,
}

impl FarInbox {
    /// Queues `message`, received from `link`.
    pub fn push(&mut self, link: Entity, message: FarToClient) {
        if self.queue.len() >= self.max_queued {
            self.overflowed += 1;
            if matches!(message, FarToClient::Tile { .. }) {
                match self.overflow_acks.iter_mut().find(|(l, _)| *l == link) {
                    Some((_, count)) => *count += 1,
                    None => self.overflow_acks.push((link, 1)),
                }
            }
            return;
        }
        self.queue.push_back((link, message));
    }

    /// Takes the bounds from the settings (at least one message and one tile).
    pub fn set_limits(&mut self, settings: &FarViewSettings) {
        self.max_queued = settings.max_inbox.max(1);
        self.max_held = settings.max_tiles_held.max(1);
    }

    /// Whether no message waits.
    pub fn is_empty(&self) -> bool {
        self.queue.is_empty() && self.overflow_acks.is_empty()
    }

    /// Applies the waiting messages in order into `tiles` until `budget` is spent, at least
    /// one.
    pub fn apply(
        &mut self,
        tiles: &mut FarTiles,
        shown: &mut ShownRealm,
        registry: &BlockRegistry,
        budget: Duration,
    ) -> FarApplied {
        let started = Instant::now();
        let mut out = FarApplied {
            acks: std::mem::take(&mut self.overflow_acks),
            ..FarApplied::default()
        };
        while out.applied == 0 || started.elapsed() < budget {
            let Some((link, message)) = self.queue.pop_front() else {
                break;
            };
            out.applied += 1;
            let is_left = shown.awaits(Marked::Far);
            match message {
                FarToClient::EnterRealm { epoch } => shown.marked(Marked::Far, epoch),
                FarToClient::Tile { .. } | FarToClient::TileUnload { .. } if is_left => {}
                FarToClient::Tile {
                    key,
                    revision,
                    payload,
                } => {
                    match out.acks.iter_mut().find(|(l, _)| *l == link) {
                        Some((_, count)) => *count += 1,
                        None => out.acks.push((link, 1)),
                    }
                    let new_key = !tiles.holds(key.key());
                    if new_key && tiles.len() >= self.max_held {
                        debug!(key = ?key.key(), "far tile past the held tiles' bound dropped");
                        tiles.count_dropped();
                        out.dropped += 1;
                        continue;
                    }
                    match decode_tile(payload.as_bytes(), registry) {
                        Ok(tile) => tiles.receive(key.key(), revision, tile),
                        Err(error) => {
                            debug!(key = ?key.key(), revision, %error, "far tile dropped");
                            tiles.count_dropped();
                            out.dropped += 1;
                        }
                    }
                }
                FarToClient::TileUnload { key } => {
                    out.despawn.extend(tiles.unload(key.key()));
                }
                FarToClient::FarView { chunks } => out.granted = Some(chunks),
            }
        }
        out
    }
}

/// Moves every far message lightyear received this frame into the [`FarInbox`] (lightyear
/// drops unread messages in `Last`), whether or not the registry is installed yet.
fn receive_far_messages(
    mut links: Query<'_, '_, (Entity, &mut MessageReceiver<FarToClient>)>,
    mut inbox: ResMut<'_, FarInbox>,
    settings: Res<'_, FarViewSettings>,
) {
    inbox.set_limits(&settings);
    for (link, mut receiver) in &mut links {
        for message in receiver.receive() {
            inbox.push(link, message);
        }
    }
}

/// Applies the inbox under the frame's budget, despawns the unloaded tiles' slices, records
/// the far view granted, and acknowledges the tiles applied.
fn apply_far_messages(
    mut inbox: ResMut<'_, FarInbox>,
    (mut tiles, mut shown): (ResMut<'_, FarTiles>, ResMut<'_, ShownRealm>),
    blocks: Res<'_, Blocks>,
    settings: Res<'_, FarViewSettings>,
    mut granted: ResMut<'_, GrantedFarView>,
    mut senders: Query<'_, '_, &mut MessageSender<ClientIntent>>,
    mut commands: Commands<'_, '_>,
) {
    if inbox.is_empty() {
        return;
    }
    let budget_ms = crate::shading::finite_clamp(settings.inbox_budget_ms, 0.0, 100.0);
    let budget = Duration::from_secs_f32(budget_ms / 1000.0);
    let applied = inbox.apply(&mut tiles, &mut shown, &blocks.0, budget);
    for entity in applied.despawn {
        commands.entity(entity).despawn();
    }
    if let Some(chunks) = applied.granted {
        granted.set_if_neq(GrantedFarView(Some(chunks)));
        debug!(chunks, "far view granted by the server");
    }
    for (link, count) in applied.acks {
        if let Ok(mut sender) = senders.get_mut(link) {
            for count in ack_counts(count) {
                sender.send::<IntentChannel>(ClientIntent::TileAck { count });
            }
        }
    }
    if applied.dropped > 0 {
        debug!(
            dropped = applied.dropped,
            "invalid far tiles from the server dropped"
        );
    }
}

/// `received` acknowledgements as `TileAck` counts (each at most `u16::MAX`), summing to it.
pub fn ack_counts(mut received: usize) -> impl Iterator<Item = u16> {
    std::iter::from_fn(move || {
        let count = u16::try_from(received).unwrap_or(u16::MAX);
        received -= usize::from(count);
        (count > 0).then_some(count)
    })
}
