//! A look declared elsewhere made valid on this content (ADR 0043 amendment of 2026-12-21): a
//! player's look travels by names from its client (later its account) to servers whose
//! packs differ, so the server, and each client again, turns it into the nearest look its own
//! character file can draw, never refusing it.

use std::collections::BTreeSet;

use super::{Look, MAX_LOOK_PARTS, MAX_SKIN_LAYERS, MAX_TINT_CHANNELS, SkinsDef, added_by};

/// The look `declared` becomes on `def`, always valid (`validate_look` passes on any input,
/// given a valid `def`):
/// - an unknown shape becomes the default shape;
/// - the shape's body comes first, whatever was declared in its categories: no look changes or
///   removes it (the owner, 2026-12-21: the base is the player's body), and the cap below never
///   drops it, so a character is always drawn;
/// - per other category, in draw order: a layer of that category and shape is kept; a category left
///   out stays bare (the player's choice); a layer unknown, of another category or of another
///   shape takes the default's layer of that category, if it fits the shape, else none;
/// - unknown categories, and layers past [`MAX_SKIN_LAYERS`], are dropped: those of the categories packs
///   add before the character's own;
/// - per channel: a colour within its palette is kept, a missing or out-of-range one takes the
///   default's colour; unknown channels are dropped. A colour of a pack's, of a channel it adds or of
///   its palette for one of the character's, is kept while it is there and there is room, one palette to
///   a channel, the first by its name;
/// - an unknown part is not worn, and nothing takes its place; of several of one slot, the first by its
///   id is; those past [`MAX_LOOK_PARTS`] are dropped.
#[must_use]
pub fn resolve_look(def: &SkinsDef, declared: &Look) -> Look {
    let shape = if def.shapes.contains_key(&declared.shape) {
        declared.shape.clone()
    } else {
        def.defaults.shape.clone()
    };
    let fits = |id: &str, category: &str| {
        def.layers
            .get(id)
            .is_some_and(|layer| layer.category == category && layer.shape == shape)
    };
    let mut layers = std::collections::BTreeMap::new();
    if let Some(body) = def.shapes.get(&shape).map(|s| &s.body) {
        layers.extend(body.iter().map(|(c, id)| (c.clone(), id.clone())));
    }
    let (own, added): (Vec<_>, Vec<_>) =
        (def.categories.iter()).partition(|category| added_by(category).is_none());
    for category in own.into_iter().chain(added) {
        if layers.len() >= MAX_SKIN_LAYERS {
            break;
        }
        if layers.contains_key(category) {
            continue;
        }
        let Some(id) = declared.layers.get(category) else {
            continue;
        };
        let chosen = if fits(id, category) {
            Some(id)
        } else {
            def.defaults
                .layers
                .get(category)
                .filter(|default| fits(default, category))
        };
        if let Some(id) = chosen {
            layers.insert(category.clone(), id.clone());
        }
    }
    let mut colors = std::collections::BTreeMap::new();
    for channel in def.own_channels() {
        let entries = def.palettes.get(channel).map_or(0, Vec::len);
        let chosen = declared
            .colors
            .get(channel)
            .copied()
            .filter(|&index| usize::from(index) < entries)
            .or_else(|| def.defaults.colors.get(channel).copied())
            .unwrap_or(0);
        colors.insert(channel.clone(), chosen);
    }
    let mut recolored = BTreeSet::new();
    for (id, &entry) in &declared.colors {
        if colors.len() >= MAX_TINT_CHANNELS {
            break;
        }
        let palette = def.palettes.get(id).filter(|_| added_by(id).is_some());
        if palette.is_some_and(|ramps| usize::from(entry) < ramps.len())
            && (def.recolored_by(id)).is_none_or(|channel| recolored.insert(channel))
        {
            colors.insert(id.clone(), entry);
        }
    }
    let mut slots = BTreeSet::new();
    let parts = declared.parts.iter().filter(|id| {
        let part = def.parts.get(*id);
        part.is_some_and(|part| slots.insert(part.slot.as_str()))
    });
    let parts = parts.take(MAX_LOOK_PARTS).cloned().collect();
    Look {
        shape,
        layers,
        colors,
        parts,
    }
}
