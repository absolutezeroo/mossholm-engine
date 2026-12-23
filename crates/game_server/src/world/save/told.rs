//! Players told that the world no longer saves: once the saves halted ([`ChunkSaves::halted`]),
//! each link with a player gets one `WorldToClient::SavesStopped`. Their edits are refused from
//! then on, and what they do is not kept: without a word, they would play on for nothing. A login
//! is refused meanwhile (`RefusalReason::NotSaving`), so few links are told, once each.

use bevy::prelude::*;
use game_net::WorldChannel;
use game_protocol::WorldToClient;
use lightyear::prelude::MessageSender;

use super::ChunkSaves;
use crate::streaming::ChunkStream;

/// This link was told that the world no longer saves.
#[derive(Component)]
pub(super) struct ToldSavesStopped;

/// A condition: the saves halted, for the rest of the run.
pub(super) fn saves_halted(saves: Res<'_, ChunkSaves>) -> bool {
    saves.halted()
}

/// Tells each link in game (it has a chunk stream) that was not told yet, but one cut off
/// ([`ChunkStream::cut_off`]).
pub(super) fn tell_saves_stopped(
    mut links: Query<
        '_,
        '_,
        (Entity, &ChunkStream, &mut MessageSender<WorldToClient>),
        Without<ToldSavesStopped>,
    >,
    mut commands: Commands<'_, '_>,
) {
    for (link, stream, mut sender) in &mut links {
        if stream.cut_off() {
            continue;
        }
        sender.send::<WorldChannel>(WorldToClient::SavesStopped);
        commands.entity(link).insert(ToldSavesStopped);
    }
}
