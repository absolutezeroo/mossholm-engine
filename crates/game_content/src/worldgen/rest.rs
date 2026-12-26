//! What keeps the fluid a world generates at rest ([`fluid_rest_hash`], ADR 0047): a fingerprint of
//! all that a flow reads of the blocks the land is made of. The generator lays fluid that has nothing
//! to do; while the fingerprint is the one the world was made with, that still holds, and no fluid
//! nobody touched is looked at. Pure.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::{BlockId, BlockRegistry, Cell, Face, registry::BlockType, shape::FaceSupport};

use crate::blocks::{Flooding, FluidReaction, FluidRule};

/// Keeps this hash apart from every other; a change of what is hashed changes the number.
const DOMAIN: &[u8] = b"mossholm fluid rest v1\0";

/// The fingerprint, in hexadecimal, of what a flow reads of the blocks `land` names, by the day's
/// `registry`, `fluids` and `floodable`: state by state whether fluid fits the cell and which faces
/// stop it; which fluids wash the block away; for a fluid, how it thins, seeks a way down, renews
/// itself and reacts. Delays are left out: they say when a fluid moves, not whether it does.
///
/// `land` is the world's frozen generator settings, `worldgen.ron` and its fragments, as text. Every
/// word of it that is a block type's name counts: the settings name blocks in many places, and one
/// more (a comment's) costs at worst a check that finds nothing. The texts never change, so a block
/// added to the content leaves the fingerprint alone.
#[must_use]
pub fn fluid_rest_hash<'a>(
    land: impl IntoIterator<Item = &'a str>,
    registry: &BlockRegistry,
    fluids: &BTreeMap<String, FluidRule>,
    floodable: &BTreeMap<String, Flooding>,
) -> String {
    let named: BTreeMap<&str, BlockType> = land
        .into_iter()
        .flat_map(|text| text.split(|c: char| !is_name_char(c)))
        .filter_map(|word| Some((word, type_named(registry, word)?)))
        .collect();
    let mut states: BTreeMap<BlockType, Vec<(String, BlockId)>> = BTreeMap::new();
    for id in registry.ids() {
        if let Some(block) = registry.block_type(id)
            && registry.canonical(id) == id
        {
            // By their properties: an id says only when the world met the state, and a block may
            // have been renamed since.
            let key = registry.state_key(id).unwrap_or_default();
            let properties = key.find('[').and_then(|at| key.get(at..));
            let state = (properties.unwrap_or_default().to_owned(), id);
            states.entry(block).or_default().push(state);
        }
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update(DOMAIN);
    for (name, block) in named {
        text(&mut hasher, name);
        let mut states = states.remove(&block).unwrap_or_default();
        states.sort();
        count(&mut hasher, states.len());
        for (properties, id) in states {
            text(&mut hasher, &properties);
            hasher.update(&state_bytes(registry, id));
        }
        let today = registry.type_name(block).unwrap_or(name);
        flooding(&mut hasher, floodable.get(today));
        fluid(&mut hasher, fluids.get(today));
    }
    hasher.finalize().to_hex().to_string()
}

/// A character of a `namespace:path` name.
fn is_name_char(c: char) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | ':')
}

/// The type `word` names, by its name or by one it had before.
fn type_named(registry: &BlockRegistry, word: &str) -> Option<BlockType> {
    // Most words are keys and numbers.
    if !word.contains(':') {
        return None;
    }
    registry
        .type_of(word)
        .or_else(|| registry.id_of(word).and_then(|id| registry.block_type(id)))
}

/// Whether fluid fits the state's cell, the faces that stop it, and the fluid the state is.
fn state_bytes(registry: &BlockRegistry, id: BlockId) -> [u8; 4] {
    let cell = Cell::single(id);
    let stops = Face::ALL
        .into_iter()
        .filter(|&face| registry.cell_support_offered(cell, face) == FaceSupport::Full)
        .fold(0, |mask, face| mask | (1 << face as u8));
    let (level, falling) = registry
        .fluid(id)
        .map_or((u8::MAX, false), |fluid| (fluid.level, fluid.falling));
    [
        registry.holds_fluid(cell).into(),
        stops,
        level,
        falling.into(),
    ]
}

fn flooding(hasher: &mut blake3::Hasher, flooding: Option<&Flooding>) {
    match flooding {
        None => hasher.update(&[0]),
        Some(Flooding { by: None }) => hasher.update(&[1]),
        Some(Flooding { by: Some(by) }) => {
            hasher.update(&[2]);
            // The order they are written in changes nothing.
            let by: BTreeSet<&String> = by.iter().collect();
            count(hasher, by.len());
            for name in by {
                text(hasher, name);
            }
            hasher
        }
    };
}

fn fluid(hasher: &mut blake3::Hasher, rule: Option<&FluidRule>) {
    let Some(rule) = rule else {
        hasher.update(&[0]);
        return;
    };
    let (sources, needs_support) = rule.spread.renewable.map_or((0, false), |renewal| {
        (renewal.sources, renewal.needs_support)
    });
    hasher.update(&[
        1,
        rule.spread.drop_off,
        rule.spread.slope_search,
        sources,
        needs_support.into(),
    ]);
    // In their order: the first that applies acts.
    count(hasher, rule.reactions.len());
    for reaction in &rule.reactions {
        // Without `..`: a field more is decided here.
        let FluidReaction {
            with,
            with_state,
            side,
            state,
            turns,
            gives,
            delay_ms: _,
        } = reaction;
        text(hasher, with);
        text(
            hasher,
            &format!("{with_state:?} {side:?} {state:?} {turns:?}"),
        );
        count(hasher, gives.0.len());
        for outcome in &gives.0 {
            text(hasher, &outcome.name);
            hasher.update(&outcome.weight.to_le_bytes());
        }
    }
}

fn count(hasher: &mut blake3::Hasher, count: usize) {
    hasher.update(&(count as u64).to_le_bytes());
}

/// A text with its length first, so that two never read as one.
fn text(hasher: &mut blake3::Hasher, text: &str) {
    count(hasher, text.len());
    hasher.update(text.as_bytes());
}

#[cfg(test)]
mod tests;
