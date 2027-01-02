//! Container loads (ADR 0088): the stacks of one cell, read on the chunk readers' queue when
//! somebody first needs them. The tick starts one without waiting
//! ([`ChunkLoads::try_load_container`]) and polls it, as a player load.

use async_channel::{Receiver, TryRecvError, TrySendError};
use game_voxel::BlockPos;
use sqlx::sqlite::SqliteConnection;

use super::{ChunkLoads, LoadRequest, TryLoadError};
use crate::item::{MAX_CONTAINER_STACKS, StoredStack, cell_id, stacks_of};
use crate::{DbError, RealmId};

/// The answer to one container load: its stacks in slot order. [`DbError::Corrupt`]: rows this
/// build cannot read, the container then stays closed and is never taken for empty.
/// [`DbError::Closed`]: the database stopped. Any other error is transient.
pub type ContainerLoadAnswer = Result<Vec<StoredStack>, DbError>;

/// A container load on its way. Dropping it gives the answer up.
#[derive(Debug)]
#[must_use = "dropping a pending load gives its answer up"]
pub struct PendingContainerLoad {
    answer: Receiver<ContainerLoadAnswer>,
}

impl PendingContainerLoad {
    /// The answer if it came, else the load itself back (still pending). Never waits.
    pub fn try_answer(self) -> Result<ContainerLoadAnswer, Self> {
        match self.answer.try_recv() {
            Ok(answer) => Ok(answer),
            Err(TryRecvError::Empty) => Err(self),
            Err(TryRecvError::Closed) => Ok(Err(DbError::Closed)),
        }
    }
}

impl ChunkLoads {
    /// Starts loading the stacks of the container in `cell` of `realm` without waiting: for a system
    /// (INV-09). A cell whose writes are not all committed is never asked for: its chunk stays in
    /// memory until they are, and the server keeps what it read until the chunk leaves.
    pub fn try_load_container(
        &self,
        realm: RealmId,
        cell: BlockPos,
    ) -> Result<PendingContainerLoad, TryLoadError> {
        let (reply, answer) = async_channel::bounded(1);
        match self
            .requests
            .try_send(LoadRequest::Container { realm, cell, reply })
        {
            Ok(()) => Ok(PendingContainerLoad { answer }),
            Err(TrySendError::Full(_)) => Err(TryLoadError::Full),
            Err(TrySendError::Closed(_)) => Err(TryLoadError::Closed),
        }
    }
}

/// The stacks of `cell` of `realm`.
pub(super) async fn load(
    connection: &mut SqliteConnection,
    (realm, cell): (RealmId, BlockPos),
) -> ContainerLoadAnswer {
    if !cell.is_in_world() {
        return Err(DbError::InvalidRead(
            "a container outside the world".to_owned(),
        ));
    }
    stacks_of(connection, (1, cell_id(realm, cell)), MAX_CONTAINER_STACKS).await
}
