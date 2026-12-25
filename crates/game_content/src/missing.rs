//! A world's missing content (ADR 0037): the placeholders of its block table (rows no pack
//! defines any more, ADR 0009) whose removal no person has accepted yet. Pure: the server reads
//! the table and the ids already removed (`world_meta`'s `removed_blocks`) from the world
//! database, and decides with this what the world needs before it opens.
//!
//! Consent is bound to exactly what is removed, in one world, once: [`MissingContent::token`]
//! is a short hash of the world's folder id, the number of removals the world accepted so far
//! and the sorted missing keys, so a token given for one set never removes another, nor the
//! same set in another world, nor the same set again after a removal (a flag left in a
//! service's command line, Forge 1.12's sticky flag, consents to nothing later).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use game_voxel::{BlockId, BlockRegistry, ChunkPos};

use crate::blocks::WorldBlocks;

/// Characters of a [`ConsentToken`]: 12 hexadecimal digits (48 bits of the hash). It names a
/// set, it guards nothing: short enough to type, long enough never to match another set.
pub const TOKEN_LEN: usize = 12;

/// Hashed before the keys, so the token of a set is no other hash of the same bytes.
const TOKEN_DOMAIN: &[u8] = b"mossholm missing content v1\0";

/// The same for a set of chunks: a token given for one kind of consent is never one of the other.
const CHUNKS_TOKEN_DOMAIN: &[u8] = b"mossholm unreadable chunks v1\0";

/// The same for the token of a new version of the generator.
const LAND_TOKEN_DOMAIN: &[u8] = b"mossholm new land v1\0";

/// One missing row of the table: its id and its stored key.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct MissingBlock {
    pub id: BlockId,
    pub key: String,
}

impl MissingBlock {
    /// The block name of its key (`ns:path`, without properties).
    #[must_use]
    pub fn block(&self) -> &str {
        block_of(&self.key)
    }

    /// The pack its block came from: the namespace of its name.
    #[must_use]
    pub fn pack(&self) -> &str {
        let block = self.block();
        block.split_once(':').map_or(block, |(pack, _)| pack)
    }
}

/// The blocks a world holds that no pack defines and no removal covers yet, in id order.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct MissingContent {
    blocks: Vec<MissingBlock>,
}

/// What [`MissingContent::detect`] found at an open.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Detection {
    /// What needs a person's consent before the world opens.
    pub missing: MissingContent,
    /// The ids still removed: the earlier removals whose blocks are still missing. The server
    /// writes it back when it differs from what it read.
    pub removed: BTreeSet<BlockId>,
    /// Removed ids whose pack is back (no longer placeholders): their cells were removed, so
    /// nothing of them remains, and dropping them from `removed` makes a later loss of that
    /// pack missing content again rather than unseen.
    pub restored: Vec<BlockId>,
}

impl MissingContent {
    /// The missing content of `world` given the ids an accepted removal already covers
    /// (`removed`): every placeholder row not among them. An id of `removed` that is no
    /// placeholder any more is reported as restored (its pack is back), one past the table is
    /// dropped (it names nothing).
    #[must_use]
    pub fn detect(world: &WorldBlocks, removed: &BTreeSet<BlockId>) -> Detection {
        Self::detect_in(&world.registry, &world.placeholders, removed)
    }

    /// [`MissingContent::detect`] from a world's registry and the keys of its placeholders
    /// (what an opened world keeps of its [`WorldBlocks`]).
    #[must_use]
    pub fn detect_in(
        registry: &BlockRegistry,
        placeholder_keys: &[String],
        removed: &BTreeSet<BlockId>,
    ) -> Detection {
        let placeholders: BTreeMap<BlockId, &str> = placeholder_keys
            .iter()
            .filter_map(|key| Some((registry.id_of(key)?, key.as_str())))
            .collect();
        let blocks = placeholders
            .iter()
            .filter(|(id, _)| !removed.contains(id))
            .map(|(&id, &key)| MissingBlock {
                id,
                key: key.to_owned(),
            })
            .collect();
        let still: BTreeSet<BlockId> = removed
            .iter()
            .copied()
            .filter(|id| placeholders.contains_key(id))
            .collect();
        let restored = removed
            .iter()
            .copied()
            .filter(|&id| !still.contains(&id) && registry.name(id).is_some())
            .collect();
        Detection {
            missing: Self { blocks },
            removed: still,
            restored,
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// Every missing row, in id order.
    #[must_use]
    pub fn blocks(&self) -> &[MissingBlock] {
        &self.blocks
    }

    /// Whether `id` is missing (a binary search: the rows are in id order).
    #[must_use]
    pub fn contains(&self, id: BlockId) -> bool {
        self.blocks
            .binary_search_by_key(&id, |block| block.id)
            .is_ok()
    }

    /// The missing block names (a block with states counts once), sorted.
    #[must_use]
    pub fn block_names(&self) -> Vec<&str> {
        let names: BTreeSet<&str> = self.blocks.iter().map(MissingBlock::block).collect();
        names.into_iter().collect()
    }

    /// Each pack missing blocks come from, with how many of its blocks are missing (a block
    /// with states counts once), sorted by pack.
    #[must_use]
    pub fn packs(&self) -> Vec<(&str, usize)> {
        let mut packs: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for block in &self.blocks {
            packs.entry(block.pack()).or_default().insert(block.block());
        }
        packs
            .into_iter()
            .map(|(pack, blocks)| (pack, blocks.len()))
            .collect()
    }

    /// The token that consents to removing exactly this set from the world whose folder id is
    /// `world`, after its `removals` accepted removals (module doc): a hash of those and the
    /// keys, sorted, each text with its length (so no two inputs share their bytes).
    #[must_use]
    pub fn token(&self, world: &str, removals: u64) -> ConsentToken {
        let keys: BTreeSet<&str> = self.blocks.iter().map(|block| block.key.as_str()).collect();
        let mut hasher = blake3::Hasher::new();
        hasher.update(TOKEN_DOMAIN);
        hash_text(&mut hasher, world);
        hasher.update(&removals.to_le_bytes());
        for key in keys {
            hash_text(&mut hasher, key);
        }
        ConsentToken::of(&hasher)
    }
}

/// The token a person gives to consent to a removal ([`MissingContent::token`]) or to the
/// repair of unreadable chunks ([`ConsentToken::for_chunks`]), or to land made by another version of
/// the generator ([`ConsentToken::for_new_land`]): lowercase hexadecimal,
/// [`TOKEN_LEN`] digits.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct ConsentToken(String);

/// Why a typed token is no token at all (a token of another set is a valid token that does
/// not match: see [`ConsentToken::matches`]).
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
#[error("a consent token is {TOKEN_LEN} hexadecimal digits")]
pub struct BadToken;

impl ConsentToken {
    /// A token as a person typed it: surrounding spaces and upper case accepted.
    pub fn parse(text: &str) -> Result<Self, BadToken> {
        let text = text.trim();
        if text.len() != TOKEN_LEN || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(BadToken);
        }
        Ok(Self(text.to_ascii_lowercase()))
    }

    /// The token that consents to generating exactly `chunks` again, saved but unreadable, in
    /// the world whose folder id is `world`, after its `repairs` accepted repairs.
    #[must_use]
    pub fn for_chunks(world: &str, repairs: u64, chunks: &BTreeSet<ChunkPos>) -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(CHUNKS_TOKEN_DOMAIN);
        hash_text(&mut hasher, world);
        hasher.update(&repairs.to_le_bytes());
        for chunk in chunks {
            for axis in [chunk.x, chunk.y, chunk.z] {
                hasher.update(&axis.to_le_bytes());
            }
        }
        Self::of(&hasher)
    }

    /// The token that consents to going on, in the world whose folder id is `world`, with the land of
    /// the generator's version `to` where nobody went under its version `from`.
    #[must_use]
    pub fn for_new_land(world: &str, from: u32, to: u32) -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(LAND_TOKEN_DOMAIN);
        hash_text(&mut hasher, world);
        hasher.update(&from.to_le_bytes());
        hasher.update(&to.to_le_bytes());
        Self::of(&hasher)
    }

    /// The first [`TOKEN_LEN`] digits of what `hasher` was given.
    fn of(hasher: &blake3::Hasher) -> Self {
        let hex = hasher.finalize().to_hex();
        Self(hex.as_str().get(..TOKEN_LEN).unwrap_or_default().to_owned())
    }

    /// Whether this token consents to removing `missing`, and only that, from the world
    /// `world` after its `removals` removals ([`MissingContent::token`]).
    #[must_use]
    pub fn matches(&self, missing: &MissingContent, world: &str, removals: u64) -> bool {
        !missing.is_empty() && *self == missing.token(world, removals)
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ConsentToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// `text` into `hasher`, its length first.
fn hash_text(hasher: &mut blake3::Hasher, text: &str) {
    let len = u64::try_from(text.len()).unwrap_or(u64::MAX);
    hasher.update(&len.to_le_bytes());
    hasher.update(text.as_bytes());
}

/// The block name of a stored key (`ns:path[properties]`): what precedes its properties.
fn block_of(key: &str) -> &str {
    key.split_once('[').map_or(key, |(block, _)| block)
}

#[cfg(test)]
mod tests;
