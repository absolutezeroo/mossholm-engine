//! Player loads answered by hand (feature `test-support`, for other crates' tests): a
//! [`PlayerLoads`] whose requests a test takes and answers itself, so that a join can be
//! held loading for as many ticks as wanted, answered with any outcome, or given up.

use async_channel::{Receiver, Sender};

use super::LoadRequest;
use super::player::{PlayerLoadAnswer, PlayerLoads};
use crate::IdentityKey;

/// The requests of [`manual_player_loads`]'s loads.
#[derive(Debug)]
pub struct ManualPlayerLoads {
    requests: Receiver<LoadRequest>,
}

/// A queue of `capacity` player loads served by no reader: the test answers them with
/// [`ManualPlayerLoads::next`].
pub fn manual_player_loads(capacity: usize) -> (PlayerLoads, ManualPlayerLoads) {
    let (requests_tx, requests) = async_channel::bounded(capacity.max(1));
    (
        PlayerLoads::new(requests_tx),
        ManualPlayerLoads { requests },
    )
}

impl ManualPlayerLoads {
    /// The next player load asked for, if any.
    pub fn next(&self) -> Option<ManualPlayerLoad> {
        loop {
            match self.requests.try_recv().ok()? {
                LoadRequest::Player { identity, reply } => {
                    return Some(ManualPlayerLoad { identity, reply });
                }
                // Never: only player loads use this queue.
                LoadRequest::Chunk { .. }
                | LoadRequest::Sky { .. }
                | LoadRequest::Container { .. }
                | LoadRequest::Lying { .. }
                | LoadRequest::Creatures { .. }
                | LoadRequest::Surface { .. }
                | LoadRequest::Realm { .. } => {}
            }
        }
    }
}

/// One player load to answer.
#[derive(Debug)]
pub struct ManualPlayerLoad {
    identity: IdentityKey,
    reply: Sender<PlayerLoadAnswer>,
}

impl ManualPlayerLoad {
    /// Whose player is asked for.
    pub fn identity(&self) -> &IdentityKey {
        &self.identity
    }

    /// Its caller gave it up (dropped its pending load): a reader would skip it.
    pub fn given_up(&self) -> bool {
        self.reply.is_closed()
    }

    /// Answers it (dropped if given up meanwhile).
    pub fn answer(self, answer: PlayerLoadAnswer) {
        let _ = self.reply.try_send(answer);
    }
}
