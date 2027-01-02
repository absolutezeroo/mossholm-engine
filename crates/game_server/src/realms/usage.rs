//! What each open realm takes of the server: its players, its chunks, the columns its generator keeps. Told by `/realms` and by
//! the metrics file.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::realms::MAIN_REALM;
use game_persistence::RealmId;
use game_worldgen::ColumnShare;

use super::WorldRealms;
use crate::realm::{InRealm, RealmBlocks, Realms};
use crate::session::SessionPlayer;
use crate::world::ChunkGenerator;

/// What a realm takes.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct RealmUse {
    pub number: RealmId,
    /// The file that describes it, `pack:name`; [`MAIN_REALM`] for the main one.
    pub name: String,
    pub key: String,
    pub players: usize,
    /// Loaded.
    pub chunks: usize,
    /// Of the cache that the generators of chunks share; nothing where the land computes none.
    pub columns: ColumnShare,
}

/// A land as its use is counted.
type Used = (&'static RealmBlocks, Option<&'static ChunkGenerator>);

/// Looks at what the open realms take.
#[derive(SystemParam)]
pub(crate) struct RealmsInUse<'w, 's> {
    lands: Realms<'w, 's, Used>,
    named: Option<Res<'w, WorldRealms>>,
    players: Query<'w, 's, &'static InRealm, With<SessionPlayer>>,
}

impl RealmsInUse<'_, '_> {
    /// Each that is open, by number: the main one first.
    pub(crate) fn each(&self) -> Vec<RealmUse> {
        let used = |&number: &RealmId| {
            let (blocks, generator) = self.lands.get(number)?;
            let named = self.named.as_ref().and_then(|named| {
                let mut open = named.open();
                open.find_map(|(other, name)| (other == number).then_some(name))
            });
            let (name, key) = named.map_or((MAIN_REALM, ""), |named| {
                (named.name.as_str(), named.key.as_str())
            });
            Some(RealmUse {
                number,
                name: name.to_owned(),
                key: key.to_owned(),
                players: (self.players.iter()).filter(|of| of.0 == number).count(),
                chunks: blocks.len(),
                columns: generator.map_or_else(ColumnShare::default, ChunkGenerator::columns_kept),
            })
        };
        self.lands.numbers().iter().filter_map(used).collect()
    }
}
