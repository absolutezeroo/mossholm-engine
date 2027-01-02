//! How many clients hold each chunk ([`ChunkHolders`]), kept up to date by what the streams send
//! and unload: whether somebody holds a chunk is one lookup, never a walk over the clients
//! (INV-30).

use crate::realm::{MainMut, MainState as _};
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use game_voxel::ChunkPos;

use super::ChunkStream;

/// The clients that hold each chunk ([`ChunkStream::holds`]: it has it or is receiving it, and is
/// not cut off), counted. `stream_chunks` counts what it sends, unloads and cuts off, an observer
/// the streams that go.
#[derive(Component, Debug, Default)]
pub struct ChunkHolders(HashMap<ChunkPos, u32>);

impl ChunkHolders {
    /// Whether some client holds `pos`.
    pub fn is_held(&self, pos: ChunkPos) -> bool {
        self.0.contains_key(&pos)
    }

    /// How many clients hold `pos`.
    pub fn count(&self, pos: ChunkPos) -> u32 {
        self.0.get(&pos).copied().unwrap_or(0)
    }

    /// Chunks held by some client.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// One client that holds `chunks` (tests).
    #[cfg(test)]
    pub(crate) fn of(chunks: impl IntoIterator<Item = ChunkPos>) -> Self {
        Self(chunks.into_iter().map(|pos| (pos, 1)).collect())
    }

    /// One client more holds `pos`.
    pub(crate) fn hold(&mut self, pos: ChunkPos) {
        let count = self.0.entry(pos).or_insert(0);
        *count = count.saturating_add(1);
    }

    /// One client no longer holds these `chunks`.
    pub(crate) fn release(&mut self, chunks: impl IntoIterator<Item = ChunkPos>) {
        for pos in chunks {
            let Some(count) = self.0.get_mut(&pos) else {
                continue;
            };
            *count = count.saturating_sub(1);
            if *count == 0 {
                self.0.remove(&pos);
            }
        }
    }
}

pub(super) fn plugin(app: &mut App) {
    app.init_main::<ChunkHolders>().add_observer(release_stream);
}

/// A stream goes (its link left or was refused) or is replaced: it holds nothing more. One cut off
/// was released then.
fn release_stream(
    trigger: On<'_, '_, Discard<ChunkStream>>,
    streams: Query<'_, '_, &ChunkStream>,
    mut holders: MainMut<'_, '_, ChunkHolders>,
) {
    if let Ok(stream) = streams.get(trigger.entity)
        && !stream.cut_off()
    {
        holders.release(stream.chunks().held());
    }
}

#[cfg(test)]
mod tests {
    use game_voxel::ChunkRevision;

    use super::*;
    use crate::streaming::{Availability, StreamingLimits};

    /// Two clients of the same place, then one, then none: the chunk is held until the last goes.
    #[test]
    fn a_chunk_is_held_until_its_last_stream_goes() {
        let mut app = App::new();
        plugin(&mut app);
        let mut stream = ChunkStream::new(&StreamingLimits::default());
        stream.chunks_mut().set_centre(ChunkPos::new(0, 0, 0));
        let sent = stream
            .chunks_mut()
            .take_next(3, |_| Availability::Ready(ChunkRevision(0)));
        assert_eq!(sent.len(), 3);
        let world = app.world_mut();
        let both = [(); 2].map(|()| {
            for &(pos, _) in &sent {
                world.main_state_mut::<ChunkHolders>().unwrap().hold(pos);
            }
            world.spawn(stream.clone()).id()
        });
        let counts = |world: &World| {
            let holders = world.main_state::<ChunkHolders>().unwrap();
            sent.iter()
                .map(|&(pos, _)| holders.count(pos))
                .collect::<Vec<_>>()
        };
        assert_eq!(counts(world), [2, 2, 2]);
        world.entity_mut(both[0]).remove::<ChunkStream>();
        assert_eq!(counts(world), [1, 1, 1]);
        world.despawn(both[1]);
        assert!(world.main_state::<ChunkHolders>().unwrap().is_empty());
    }
}
