//! What things in hand take of the fluids of the world and pour there (`pours` of an item file; ADR 0047, amendment
//! of 2026-12-27), every name resolved: both sides read the same [`PoursTable`], so that it is predicted. What is
//! heard is the server's to say: neither hashed nor sent.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::{BlockId, BlockRegistry, ItemTypeId};
use serde::Serialize;

use super::load::{Names, wrong};
use crate::ContentError;
use crate::gauges::may_name;
use crate::items::ItemRegistry;

/// The most fluids that things in hand take and pour.
pub const MAX_POURED_FLUIDS: usize = 256;
/// The most types of blocks one of them washes away.
pub const MAX_WASHED_BLOCKS: usize = 8_192;

/// A fluid that things in hand take and pour.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct PouredFluid {
    /// Its block, by name.
    pub fluid: String,
    /// The blocks it washes away (`floodable`), by name, sorted.
    pub washes: Vec<String>,
    /// What holds it, by the item that does.
    pub vessels: Vec<Vessel>,
}

/// An item that holds a source of a fluid, and what it is without it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct Vessel {
    pub full: ItemTypeId,
    pub empty: ItemTypeId,
    /// What is heard where the fluid is taken, and where it is poured.
    #[serde(skip)]
    pub taken_sound: Option<String>,
    #[serde(skip)]
    pub poured_sound: Option<String>,
}

/// The fluids that things in hand take and pour, by name.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PoursTable(Vec<PouredFluid>);

impl PouredFluid {
    /// Whether it washes the block `id` away.
    #[must_use]
    pub fn washes(&self, registry: &BlockRegistry, id: BlockId) -> bool {
        (registry.block_type(id))
            .and_then(|block| registry.type_name(block))
            .is_some_and(|name| {
                let found = self.washes.binary_search_by(|one| one.as_str().cmp(name));
                found.is_ok()
            })
    }

    /// Its source: a fluid's default state.
    #[must_use]
    pub fn source(&self, registry: &BlockRegistry) -> Option<BlockId> {
        registry.default_state(registry.type_of(&self.fluid)?)
    }
}

impl PoursTable {
    /// These, if each is what a pack could say with `registry` and `items`. The problem of the first that is not.
    pub fn new(
        fluids: Vec<PouredFluid>,
        registry: &BlockRegistry,
        items: &ItemRegistry,
    ) -> Result<Self, String> {
        if fluids.len() > MAX_POURED_FLUIDS {
            let count = fluids.len();
            return Err(format!("{count} fluids, at most {MAX_POURED_FLUIDS}"));
        }
        if !fluids.is_sorted_by(|one, next| one.fluid < next.fluid) {
            return Err("the fluids are out of order".to_owned());
        }
        for one in &fluids {
            if let Some(problem) = problem(one, registry, items) {
                return Err(format!("`{}`: {problem}", one.fluid));
            }
        }
        let vessels = || fluids.iter().flat_map(|one| &one.vessels);
        let full: BTreeSet<ItemTypeId> = vessels().map(|one| one.full).collect();
        if full.len() != vessels().count() {
            return Err("an item holds two fluids".to_owned());
        }
        // Its use would be one or the other.
        if vessels().any(|one| full.contains(&one.empty)) {
            return Err("an item that holds a fluid is what another is without its own".to_owned());
        }
        Ok(Self(fluids))
    }

    /// Each fluid, in name order.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &PouredFluid> {
        self.0.iter()
    }

    /// The fluid that `item` holds.
    #[must_use]
    pub fn poured_by(&self, item: ItemTypeId) -> Option<(&PouredFluid, &Vessel)> {
        self.0.iter().find_map(|one| {
            let vessel = one.vessels.iter().find(|vessel| vessel.full == item)?;
            Some((one, vessel))
        })
    }

    /// What `item` becomes, used on the source `id`.
    #[must_use]
    pub fn filled(
        &self,
        registry: &BlockRegistry,
        item: ItemTypeId,
        id: BlockId,
    ) -> Option<&Vessel> {
        if !registry.fluid(id)?.is_source() {
            return None;
        }
        let name = registry.type_name(registry.block_type(id)?)?;
        let at = (self.0).binary_search_by(|one| one.fluid.as_str().cmp(name));
        let one = self.0.get(at.ok()?)?;
        one.vessels.iter().find(|vessel| vessel.empty == item)
    }

    /// Whether `item` takes some fluid.
    #[must_use]
    pub fn takes(&self, item: ItemTypeId) -> bool {
        let mut vessels = self.0.iter().flat_map(|one| &one.vessels);
        vessels.any(|vessel| vessel.empty == item)
    }
}

/// What is wrong with `one`, whoever wrote it.
fn problem(
    one: &PouredFluid,
    registry: &BlockRegistry,
    items: &ItemRegistry,
) -> Option<&'static str> {
    let is_source = |id| registry.fluid(id).is_some_and(|state| state.is_source());
    if !one.source(registry).is_some_and(is_source) {
        return Some("it is no fluid");
    }
    if one.washes.len() > MAX_WASHED_BLOCKS
        || !one.washes.is_sorted_by(|one, next| one < next)
        || one
            .washes
            .iter()
            .any(|name| registry.type_of(name).is_none())
    {
        return Some("the blocks it washes away are too many, out of order, or none there is");
    }
    if one.vessels.is_empty() || !one.vessels.is_sorted_by(|one, next| one.full < next.full) {
        return Some("held by nothing, or by items out of order");
    }
    let empty: BTreeSet<ItemTypeId> = one.vessels.iter().map(|one| one.empty).collect();
    if empty.len() != one.vessels.len() {
        return Some("two items are the same without it: which one it would fill is not known");
    }
    for vessel in &one.vessels {
        let (Some(full), Some(empty)) = (items.get(vessel.full), items.get(vessel.empty)) else {
            return Some("held by an item there is not");
        };
        if full.places.is_some() {
            return Some("an item that holds a fluid places a block: its use is one or the other");
        }
        if full.durability.is_some() || empty.durability.is_some() {
            return Some(
                "an item that is filled and emptied does not wear: it is another each time",
            );
        }
        if full.holds.is_some() || empty.holds.is_some() {
            return Some("an item that is filled and emptied holds no stacks: they would be lost");
        }
        // One that is consumed waits for that, and to be poured too.
        if empty.cooldown.is_some() || (full.cooldown.is_some() && full.consumed.is_none()) {
            return Some("taking a fluid and pouring it wait for no `cooldown`");
        }
    }
    None
}

/// The `pours` of the items of `names`, resolved; what is wrong is told in `errors`.
pub(super) fn load_pours(names: &Names<'_>, errors: &mut Vec<ContentError>) -> PoursTable {
    let loaded = names.loaded;
    let before = errors.len();
    let mut fluids: BTreeMap<&str, Vec<Vessel>> = BTreeMap::new();
    // What each empty item becomes with each fluid, to name both where two would be.
    let mut filled: BTreeMap<(ItemTypeId, &str), &str> = BTreeMap::new();
    for (item, rules) in loaded.rules.pouring.iter() {
        let at = format!("item `{item}`, `pours`");
        let pack = item
            .split_once(':')
            .and_then(|(pack, _)| loaded.manifest(pack));
        // An item whose file is wrong otherwise is told already.
        let (Some(pack), Some(full)) = (pack, loaded.items.id_of(item)) else {
            continue;
        };
        let fluid = rules.fluid.as_str();
        if let Err(problem) = may_name(pack, "block", fluid) {
            errors.push(wrong(&at, problem));
        }
        for sound in [&rules.taken_sound, &rules.poured_sound] {
            if let Some(sound) = sound
                && let Err(problem) = may_name(pack, "sound", sound)
            {
                errors.push(wrong(&at, problem));
            }
        }
        let empty = match names.item(pack, &rules.empty) {
            Ok(empty) => empty,
            Err(problem) => {
                errors.push(wrong(&at, problem));
                continue;
            }
        };
        if let Some(other) = filled.insert((empty, fluid), item) {
            let empty = &rules.empty;
            errors.push(wrong(
                &at,
                format!("`{empty}` filled with `{fluid}` is `{other}` already"),
            ));
            continue;
        }
        fluids.entry(fluid).or_default().push(Vessel {
            full,
            empty,
            taken_sound: rules.taken_sound.clone(),
            poured_sound: rules.poured_sound.clone(),
        });
    }
    if errors.len() > before {
        return PoursTable::default();
    }
    let washed_by = |fluid: &str| {
        let floodable = loaded.rules.floodable.iter();
        floodable
            .filter(|(_, by)| (by.by.as_ref()).is_none_or(|by| by.iter().any(|one| one == fluid)))
            .map(|(name, _)| name.clone())
            .collect()
    };
    let fluids = fluids.into_iter().map(|(fluid, mut vessels)| {
        vessels.sort_unstable_by_key(|vessel| vessel.full);
        PouredFluid {
            fluid: fluid.to_owned(),
            washes: washed_by(fluid),
            vessels,
        }
    });
    PoursTable::new(fluids.collect(), &loaded.registry, &loaded.items).unwrap_or_else(|problem| {
        errors.push(wrong("`pours`", problem));
        PoursTable::default()
    })
}

#[cfg(test)]
mod tests;
