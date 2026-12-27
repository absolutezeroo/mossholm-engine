//! What a thing in hand makes of the block it is used on (`worked`), every name resolved: both sides read the same
//! [`WorkedTable`], so that a press is predicted. What comes out of the block and what the item leaves are the
//! server's alone: neither hashed nor sent.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::registry::{BlockTypeDef, PropertyId, is_valid_name};
use game_voxel::{BlockId, BlockRegistry, Face, ItemTypeId};
use serde::Serialize;

use super::PoursTable;
use super::load::{Names, wrong};
use crate::ContentError;
use crate::blocks::{Condition, LootTool, MAX_WORKED_RULES, WorkedRule, state_values, turn_of};
use crate::items::ItemRegistry;
use crate::pack::PackManifest;

/// The most blocks a set of packs may have that something works.
pub const MAX_WORKED_BLOCKS: usize = 8_192;
/// The most properties one rule changes.
pub const MAX_WORKED_SET: usize = 16;

/// One rule of a block, as both sides read it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct Work {
    /// What must be in hand, one of these: in their order, each once.
    pub by: Vec<ItemTypeId>,
    /// How many of it go.
    pub takes: u16,
    /// By state index, the faces of the world it answers on, bit `Face as u8`: none in a state it is not for.
    pub faces: Vec<u8>,
    /// Whether the cell over the block must hold nothing.
    pub clear: bool,
    pub makes: Makes,
    /// The item its player gets for what is taken.
    #[serde(skip)]
    pub leaves: Option<ItemTypeId>,
    /// The table that comes out of the block.
    #[serde(skip)]
    pub gives: Option<String>,
}

/// What a rule makes of the block.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub enum Makes {
    /// Another, by name, with the values of the properties both have.
    Block(String),
    /// The same with these properties, by number, at these values, by number.
    Set(Vec<(u8, u16)>),
}

/// What is done to the world with what is in hand: the rules of the blocks that something works, by name, and the
/// fluids taken and poured.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct WorkedTable {
    blocks: BTreeMap<String, Vec<Work>>,
    pours: PoursTable,
}

/// What a player uses on a block.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct InHand {
    pub item: ItemTypeId,
    /// How many of it there are: what a rule `takes` must be there. `None` where nothing is paid for.
    pub count: Option<u16>,
}

impl WorkedTable {
    /// These, if each is a rule that `registry` and `items` can follow. The problem of the first that is not.
    pub fn new(
        blocks: Vec<(String, Vec<Work>)>,
        registry: &BlockRegistry,
        items: &ItemRegistry,
    ) -> Result<Self, String> {
        if blocks.len() > MAX_WORKED_BLOCKS {
            let count = blocks.len();
            return Err(format!("{count} blocks, at most {MAX_WORKED_BLOCKS}"));
        }
        let mut table = BTreeMap::new();
        for (name, rules) in blocks {
            if rules.is_empty() || rules.len() > MAX_WORKED_RULES {
                return Err(format!("`{name}` has {} rules", rules.len()));
            }
            for rule in &rules {
                if let Some(problem) = problem(&name, rule, registry, items) {
                    return Err(format!("`{name}`: {problem}"));
                }
            }
            if table
                .last_key_value()
                .is_some_and(|(last, _)| *last >= name)
            {
                return Err(format!("`{name}` is not after the one before it"));
            }
            table.insert(name, rules);
        }
        Ok(Self {
            blocks: table,
            pours: PoursTable::default(),
        })
    }

    /// The same, with the fluids taken and poured.
    #[must_use]
    pub fn with_pours(self, pours: PoursTable) -> Self {
        Self { pours, ..self }
    }

    /// The fluids that things in hand take and pour.
    #[must_use]
    pub fn pours(&self) -> &PoursTable {
        &self.pours
    }

    /// The rules of each block, in name order.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &[Work])> {
        self.blocks
            .iter()
            .map(|(name, rules)| (name.as_str(), rules.as_slice()))
    }

    /// Whether something in hand may work the block `id`.
    #[must_use]
    pub fn works(&self, registry: &BlockRegistry, id: BlockId) -> bool {
        self.rules(registry, id).is_some()
    }

    fn rules(&self, registry: &BlockRegistry, id: BlockId) -> Option<&[Work]> {
        let name = registry.type_name(registry.block_type(id)?)?;
        self.blocks.get(name).map(Vec::as_slice)
    }

    /// What `hand`, used on the `face` of the block `id`, makes of it: the first rule that fits, and the state
    /// written. `is_clear`: whether the cell over it holds nothing. `None`: it does nothing to it.
    #[must_use]
    pub fn worked(
        &self,
        registry: &BlockRegistry,
        id: BlockId,
        face: Face,
        hand: InHand,
        is_clear: bool,
    ) -> Option<(&Work, BlockId)> {
        let state = usize::from(registry.state_index(id)?);
        let fits = |rule: &&Work| {
            rule.by.binary_search(&hand.item).is_ok()
                && hand.count.is_none_or(|count| count >= rule.takes)
                && (rule.faces.get(state)).is_some_and(|faces| faces & (1 << face as u8) != 0)
                && (is_clear || !rule.clear)
        };
        let rule = self.rules(registry, id)?.iter().find(fits)?;
        let made = match &rule.makes {
            Makes::Block(name) => registry.like(id, registry.type_of(name)?)?,
            Makes::Set(values) => (values.iter()).try_fold(id, |id, &(property, value)| {
                registry.with_property(id, PropertyId(property), value)
            })?,
        };
        Some((rule, made))
    }
}

/// What is wrong with `rule` of the block `name`, whoever wrote it.
fn problem(
    name: &str,
    rule: &Work,
    registry: &BlockRegistry,
    items: &ItemRegistry,
) -> Option<&'static str> {
    let Some(block) = registry.type_of(name) else {
        return Some("no such block");
    };
    let properties = registry.properties(block);
    let states: usize = properties
        .iter()
        .map(|one| one.values.len().max(1))
        .product();
    if rule.by.is_empty() || rule.by.iter().any(|&item| items.get(item).is_none()) {
        return Some("worked by no item, or by one there is not");
    }
    if !rule.by.is_sorted_by(|one, next| one < next) {
        return Some("the items that work it are out of order");
    }
    if rule.faces.len() != states || rule.faces.iter().any(|faces| faces >> 6 != 0) {
        return Some("not the faces of each of its states");
    }
    match &rule.makes {
        Makes::Block(to) => {
            if to == name {
                return Some("becomes the block itself");
            }
            let Some(to) = registry.type_of(to) else {
                return Some("becomes no block");
            };
            let is_part = |of| {
                registry
                    .default_state(of)
                    .is_some_and(|id| registry.is_part(id))
            };
            if registry
                .default_state(to)
                .is_none_or(|id| id == BlockId::AIR)
            {
                return Some("becomes nothing: a block goes when it is broken");
            }
            if registry.type_fluid(to).is_some() {
                return Some("becomes a fluid, which lies in a layer of its own");
            }
            (is_part(block) || is_part(to))
                .then_some("a block of several cells changes by `set` alone")
        }
        Makes::Set(values) => {
            let known = values.iter().all(|&(property, value)| {
                let property = properties.get(usize::from(property));
                property.is_some_and(|one| usize::from(value) < one.values.len())
            });
            if values.is_empty() || values.len() > MAX_WORKED_SET || !known {
                return Some("changes no property of the block, or to a value it does not have");
            }
            None
        }
    }
}

/// The rules of the blocks of `loaded`, their names looked for; what is wrong is told in `errors`.
pub(super) fn load_worked(names: &Names<'_>, errors: &mut Vec<ContentError>) -> WorkedTable {
    let loaded = names.loaded;
    if loaded.rules.worked.is_empty() {
        return WorkedTable::default();
    }
    let defs = loaded.registry.type_defs();
    let defs: BTreeMap<&str, &BlockTypeDef> =
        defs.iter().map(|def| (def.name.as_str(), def)).collect();
    let mut blocks = Vec::with_capacity(loaded.rules.worked.len());
    let before = errors.len();
    for (block, rules) in &loaded.rules.worked {
        let pack = block
            .split_once(':')
            .and_then(|(pack, _)| loaded.manifest(pack));
        let (Some(pack), Some(def)) = (pack, defs.get(block.as_str())) else {
            continue;
        };
        let mut made = Vec::with_capacity(rules.len());
        for (number, rule) in (1..).zip(rules) {
            let mut told = Vec::new();
            let work = resolved(names, pack, def, rule, &mut told);
            if told.is_empty() {
                let found = problem(block, &work, &loaded.registry, &loaded.items);
                told.extend(found.map(str::to_owned));
            }
            if told.is_empty() && work.faces.iter().all(|&faces| faces == 0) {
                told.push("it would never change anything".to_owned());
            }
            let at = format!("block `{block}`");
            let told = told.into_iter();
            errors.extend(told.map(|what| wrong(&at, format!("`worked`, rule {number}: {what}"))));
            made.push(work);
        }
        blocks.push((block.clone(), made));
    }
    if errors.len() > before {
        return WorkedTable::default();
    }
    WorkedTable::new(blocks, &loaded.registry, &loaded.items).unwrap_or_else(|problem| {
        errors.push(wrong("worked", problem));
        WorkedTable::default()
    })
}

fn resolved(
    names: &Names<'_>,
    pack: &PackManifest,
    def: &BlockTypeDef,
    rule: &WorkedRule,
    told: &mut Vec<String>,
) -> Work {
    let by = held(names, pack, &rule.by).unwrap_or_else(|problem| {
        told.push(problem);
        Vec::new()
    });
    let leaves = rule.leaves.as_ref().map(|item| names.item(pack, item));
    let leaves = leaves.transpose().unwrap_or_else(|problem| {
        told.push(problem);
        None
    });
    let makes = if let Some(into) = &rule.into {
        // Any block of another pack may be named, once that pack is depended on.
        if !is_valid_name(into) {
            told.push(format!("`{into}` is no name of a block, `pack:name`"));
        } else if let Err(problem) = crate::gauges::may_name(pack, "block", into) {
            told.push(problem);
        } else if names.loaded.registry.type_of(into).is_none() {
            told.push(format!("no loaded pack has the block `{into}`"));
        }
        Makes::Block(into.clone())
    } else {
        let mut values = Vec::new();
        for (property, Condition(wanted)) in &rule.set {
            for value in wanted {
                values.extend(number_of(def, property, value, told));
            }
        }
        Makes::Set(values)
    };
    for (property, Condition(values)) in &rule.when {
        for value in values {
            number_of(def, property, value, told);
        }
    }
    let faces = (0..def.state_keys().len())
        .map(|state| faces_in(def, state, rule))
        .collect();
    Work {
        by,
        takes: rule.takes,
        faces,
        clear: rule.above.is_some(),
        makes,
        leaves,
        gives: rule.gives.clone(),
    }
}

/// The faces of the world on which `rule` answers in the state of index `state` of `def`: none in one it is not
/// for, nor in one it would leave as it is, which the rules after it may take.
fn faces_in(def: &BlockTypeDef, state: usize, rule: &WorkedRule) -> u8 {
    let values = state_values(def, state);
    let is = |(property, Condition(wanted)): (&String, &Condition)| {
        let own = values.get(property.as_str());
        own.is_some_and(|own| wanted.iter().any(|one| one == own))
    };
    if !rule.when.iter().all(is) || (!rule.set.is_empty() && rule.set.iter().all(is)) {
        return 0;
    }
    if rule.faces.is_empty() {
        return 0b11_1111;
    }
    let turn = turn_of(&values);
    (rule.faces.iter()).fold(0, |mask, face| mask | 1 << turn.face(face.face()) as u8)
}

/// The numbers of `property` and of its `value` in `def`.
fn number_of(
    def: &BlockTypeDef,
    property: &str,
    value: &str,
    told: &mut Vec<String>,
) -> Option<(u8, u16)> {
    let at = def.properties.iter().position(|one| one.name == property);
    let Some((at, known)) = at.and_then(|at| Some((at, def.properties.get(at)?))) else {
        told.push(format!("the block has no property `{property}`"));
        return None;
    };
    let Some(value) = known.values.iter().position(|one| one == value) else {
        told.push(format!("`{value}` is not a value of `{property}`"));
        return None;
    };
    Some((u8::try_from(at).ok()?, u16::try_from(value).ok()?))
}

/// The items that `by` is said of, in their order.
fn held(names: &Names<'_>, pack: &PackManifest, by: &LootTool) -> Result<Vec<ItemTypeId>, String> {
    let of = match by {
        LootTool::Item(item) => return Ok(vec![names.item(pack, item)?]),
        LootTool::Tag(tag) => return names.items(pack, &format!("#{tag}")),
        LootTool::Class(of) => of,
    };
    crate::gauges::may_name(pack, "class of tools", &of.class)?;
    let tools = names.loaded.items.iter().filter(|(_, item)| {
        let tool = item.tool.as_ref();
        tool.is_some_and(|tool| tool.class == of.class && tool.tier >= of.tier)
    });
    let tools: BTreeSet<ItemTypeId> = tools.map(|(id, _)| id).collect();
    if tools.is_empty() {
        let (class, tier) = (&of.class, of.tier);
        return Err(format!(
            "no item is a tool `{class}` of tier {tier} or more"
        ));
    }
    Ok(tools.into_iter().collect())
}

#[cfg(test)]
mod tests;
