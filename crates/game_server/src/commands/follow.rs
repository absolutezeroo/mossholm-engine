//! The word `follow` of `/time`, `/weather`, `/danger` and `/pvp`, typed in a realm beside the main one (ADR 0109): what these commands
//! changed there is undone, and that realm is as its file says, or as in the main one, now and as that changes.

use bevy::prelude::*;
use game_persistence::{MetaKey, RealmId};
use game_protocol::ReplyText;

use super::CommandResult;
use crate::realms::follows_again;
use crate::world::ChunkSaves;

pub(super) const FOLLOW: &str = "follow";

/// Undoes what was changed of `key` in `realm`, once it is known that it is saved.
pub(super) fn follow(
    commands: &mut Commands<'_, '_>,
    saves: &mut ChunkSaves,
    realm: RealmId,
    key: MetaKey,
) -> CommandResult {
    if realm.is_main() {
        return Err(ReplyText::new("mossholm.realm.is_followed", &[]));
    }
    if !saves.forget_meta(realm, key) {
        return Err(ReplyText::new("mossholm.saves.halted", &[]));
    }
    commands.queue(move |world: &mut World| follows_again(world, realm, key));
    Ok(ReplyText::new("mossholm.realm.follows", &[]))
}
