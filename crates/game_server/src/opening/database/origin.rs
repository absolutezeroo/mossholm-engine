//! Whether a world still has the content it was made with. A chunk nobody changed is generated again at each visit,
//! and is trusted only while the blocks follow the rules the generator was written for. Here is what is compared, and
//! what it says; [`super::open_world_database`] reads and writes what the world keeps of it.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use game_content::ContentHash;
use game_content::blocks::{Flooding, FluidRule};
use game_content::bodies::PackBodies;
use game_content::gauges::GaugeTable;
use game_content::items::ItemRegistry;
use game_content::modes::ModeTable;
use game_content::recipes::RecipeTable;
use game_content::screens::ScreenDefs;
use game_content::skies::PackSkies;
use game_persistence::MetaKey;
use game_voxel::BlockRegistry;

use super::ContentChange;
use crate::world::{WorldContent, WorldMeta};

/// The hash of all the content a client is told of (ADR 0012), on the ids of the world.
pub(super) fn content_hash(blocks: &BlockRegistry, content: &WorldContent) -> ContentHash {
    game_content::content_hash(
        blocks,
        &content.items,
        &content.bodies,
        &content.screens.defs,
        &content.skies,
        &content.gauges.table(),
        &content.recipes,
        &content.modes,
    )
}

/// The hash of the blocks alone: what the generator writes follows no rule of the items, the bodies, the screens, the
/// skies, the gauges, the recipes or the modes.
pub(super) fn blocks_hash(blocks: &BlockRegistry) -> ContentHash {
    game_content::content_hash(
        blocks,
        &ItemRegistry::default(),
        &PackBodies::default(),
        &ScreenDefs::default(),
        &PackSkies::default(),
        &GaugeTable::default(),
        &RecipeTable::default(),
        &ModeTable::default(),
    )
}

/// The fingerprint of what a flow reads of the blocks the land of the world `meta` is made of
/// ([`game_content::worldgen::fluid_rest_hash`]).
pub(super) fn fluid_rest(
    meta: &WorldMeta,
    blocks: &BlockRegistry,
    fluids: &BTreeMap<String, FluidRule>,
    floodable: &BTreeMap<String, Flooding>,
) -> String {
    let texts = meta.worldgen_fragments.iter().map(|part| &*part.text);
    let land = texts.chain([&*meta.worldgen]);
    game_content::worldgen::fluid_rest_hash(land, blocks, fluids, floodable)
}

/// What the world keeps of the content it had.
#[derive(Default)]
pub(super) struct Kept {
    /// [`content_hash`] when it was last opened.
    pub content: Option<String>,
    /// [`blocks_hash`] when it was made.
    pub blocks: Option<String>,
    /// [`fluid_rest`] when it was made.
    pub fluid_rest: Option<String>,
}

/// The same of the content it is opened with.
pub(super) struct Today {
    pub content: String,
    pub blocks: String,
    pub fluid_rest: String,
}

/// What comparing the two says.
#[derive(PartialEq, Eq, Debug)]
pub(super) struct Origin {
    pub change: ContentChange,
    /// See [`super::DatabaseReport::content_as_made`].
    pub content_as_made: bool,
    /// See [`super::DatabaseReport::fluid_as_made`].
    pub fluid_as_made: bool,
    /// What the world is to keep from now on, in the order to write it, and before [`MetaKey::ContentHash`]: without
    /// that one it is still a new world, so an opening stopped in between begins again.
    pub learns: Vec<(MetaKey, String)>,
}

/// Compares what the world `kept` with `today`'s content. `rest_as_made` gives [`fluid_rest`] with the fluids
/// spreading as when the world was made, which may no longer be the packs' way: its generator lays fluid by it. Only
/// asked for when the world is to learn it.
pub(super) fn judge(kept: Kept, today: Today, rest_as_made: impl FnOnce() -> String) -> Origin {
    let change = match kept.content {
        None => ContentChange::First,
        Some(previous) if previous == today.content => ContentChange::Same,
        Some(previous) => ContentChange::Changed { previous },
    };
    let new = change == ContentChange::First;
    let mut learns = Vec::new();
    let content_as_made = if new {
        learns.push((MetaKey::CreationContentHash, today.blocks));
        true
    } else {
        kept.blocks
            .is_some_and(|made_with| made_with == today.blocks)
    };
    let fluid_as_made = match kept.fluid_rest {
        Some(rested) if !new => rested == today.fluid_rest,
        // A new world, or one made before the fingerprint was kept: known from now on if its blocks are still the
        // first.
        _ if content_as_made => {
            let made = rest_as_made();
            let as_made = made == today.fluid_rest;
            learns.push((MetaKey::FluidRestHash, made));
            as_made
        }
        _ => false,
    };
    Origin {
        change,
        content_as_made,
        fluid_as_made,
        learns,
    }
}
