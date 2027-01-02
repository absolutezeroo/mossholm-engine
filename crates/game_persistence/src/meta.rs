//! What the world keeps by name, one text a key: the `world_meta` table; and what a realm has of its own of it: `realm_meta`.

use crate::RealmId;

/// A key of the `world_meta` table. Typed, so that no key is a free string.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MetaKey {
    /// The content hash of the world's block registry (ADR 0012) when the world was last
    /// opened, as `game_content::ContentHash` displays it: a change is logged.
    ContentHash,
    /// When a cheat was first used in this world (ADR 0031), UTC
    /// `YYYY-MM-DDTHH:MM:SSZ`; absent while none ever was. Written once, by the server; the
    /// world list shows it ([`peek_meta`](crate::peek_meta)).
    CheatsUsed,
    /// A content removal under way (ADR 0037): what it removes, its backup and how far it got,
    /// in the server's format. Present from the removal's first batch to its last, which
    /// deletes it: a world opened with it resumes the removal without asking again.
    ContentRemoval,
    /// The ids an accepted removal made air (ADR 0037), in the server's format: their
    /// placeholders are no longer missing content.
    RemovedBlocks,
    /// The world's clock (ADR 0052): the game ticks it has run for, in decimal; absent reads 0.
    /// Written by the ticks alone ([`TickBatch::clock`](crate::TickBatch::clock)).
    WorldClock,
    /// The repairs of unreadable spawn chunks (ADR 0037, amendment of 2026-12-23), in the
    /// server's format: how many the world accepted, and the chunks its last start could not
    /// read, which the world list offers to repair.
    ChunkRepairs,
    /// The content hash of the world's blocks, without the items, when the world was made, never changed
    /// after: a chunk no one changed is generated again at each visit, so this tells whether its
    /// blocks still follow the rules they were generated for. Absent in the worlds made before
    /// 2026-12-23.
    CreationContentHash,
    /// What a flow read of the blocks the land is made of when the world was made
    /// (`game_content::worldgen::fluid_rest_hash`, ADR 0047), never changed after. Absent in the worlds made
    /// before 2026-12-25, until one opens with the content it was made with.
    FluidRestHash,
    /// The version of the generator's code, in decimal, that makes the land nobody went to: written
    /// when a person agrees to another than the one that made the world (ADR 0020, amendment of
    /// 2026-12-25). Absent: that one, of its `world.ron`.
    LandVersion,
    /// What the hour is computed from (ADR 0080), in the server's format; absent in a world nobody
    /// opened since it has one. Written when the world opens, then by the ticks
    /// ([`TickBatch::meta`](crate::TickBatch::meta)).
    DayAnchor,
    /// What the weather is computed from (ADR 0081), in the server's format: its secret and what was
    /// asked for. Absent in a world whose sky never had a weather. Written as [`Self::DayAnchor`].
    Weather,
    /// Whether players may harm one another (ADR 0101), in the server's format; absent in a world
    /// nobody asked it of. Written by the ticks, as [`Self::DayAnchor`].
    PlayersHarmPlayers,
    /// How dangerous the world is (ADR 0108): the name of a file of the packs; absent in a world in which nobody
    /// chose. Written by the ticks, as [`Self::DayAnchor`].
    Danger,
}

impl MetaKey {
    /// Its text in the table. Never change one: worlds already store it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ContentHash => "content_hash",
            Self::CheatsUsed => "cheats_used",
            Self::ContentRemoval => "content_removal",
            Self::RemovedBlocks => "removed_blocks",
            Self::WorldClock => "world_clock",
            Self::ChunkRepairs => "chunk_repairs",
            Self::CreationContentHash => "creation_content_hash",
            Self::FluidRestHash => "fluid_rest_hash",
            Self::LandVersion => "land_version",
            Self::DayAnchor => "day_anchor",
            Self::Weather => "weather",
            Self::PlayersHarmPlayers => "players_harm_players",
            Self::Danger => "danger",
        }
    }
}

impl MetaKey {
    /// Those a realm beside the main one may have a value of its own for (`realm_meta`).
    pub const OF_REALMS: [Self; 4] = [
        Self::DayAnchor,
        Self::Weather,
        Self::PlayersHarmPlayers,
        Self::Danger,
    ];
}

/// A `world_meta` change of a tick or of a [`Rewrite`](crate::Rewrite): the key set to a value, or deleted (`None`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MetaChange {
    pub key: MetaKey,
    pub value: Option<String>,
}

/// A change of what a realm beside the main one has of its own, by a tick.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RealmMetaChange {
    pub realm: RealmId,
    /// Of a key of [`MetaKey::OF_REALMS`].
    pub change: MetaChange,
}
