//! Where a stream reads the chunks it sends ([`ChunkBytes`]): the world answers (`world::CurrentBytes`), for its
//! checkpoints too.

use game_protocol::WorldToClient;
use game_voxel::ChunkPos;

/// Where the `ChunkData` messages are read, their bytes up to date.
pub(crate) trait ChunkBytes {
    /// Whether the server has chunk `pos`.
    fn is_loaded(&self, pos: ChunkPos) -> bool;

    /// Whether the bytes of chunk `pos` can be had this tick by who can wait: they are current,
    /// or there is room for one more encoding.
    fn has_room(&self, pos: ChunkPos) -> bool;

    /// The `ChunkData` of chunk `pos` at its latest revision, encoded first if the chunk changed
    /// since (room or not). `None` if the server does not have the chunk or cannot encode it.
    fn current(&mut self, pos: ChunkPos) -> Option<&WorldToClient>;
}

impl<T: ChunkBytes> ChunkBytes for &mut T {
    fn is_loaded(&self, pos: ChunkPos) -> bool {
        (**self).is_loaded(pos)
    }

    fn has_room(&self, pos: ChunkPos) -> bool {
        (**self).has_room(pos)
    }

    fn current(&mut self, pos: ChunkPos) -> Option<&WorldToClient> {
        (**self).current(pos)
    }
}
