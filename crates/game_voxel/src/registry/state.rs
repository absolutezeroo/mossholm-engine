//! Block types and their states (step B1-2, ADR 0033): which block a state id belongs to, its
//! properties, its default state, and how to change one property, all from tables built once
//! when the registry is (struct-of-arrays, no string comparison after load).
//!
//! A block type's properties are sorted by name, each with its values in canonical order (the
//! content decides: `false, true`, ascending integers, declared enum order). A state's
//! **index** within its type is `Σ value_i · stride_i`, the last property varying fastest
//! (`stride_i` = the product of the later properties' value counts): Minecraft's order, as
//! Valence computes it. World ids are append-only, so a type's states are not contiguous ids:
//! the arithmetic runs on the index, and `states[index]` gives the state's canonical id.

use super::{BlockId, MAX_BLOCK_NAME_LEN, MAX_PROPERTIES, is_valid_name, is_valid_name_part};
use crate::shape::{ALL_FACES, StateShapes};

/// Most states one block type may have (ADR 0033 decision 1).
pub const MAX_STATES_PER_BLOCK: usize = 64;

/// A block type of this registry, in content order: in memory only, never stored nor sent.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct BlockType(pub u16);

/// A property of a block type: its index in the type's sorted properties.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct PropertyId(pub u8);

/// One property of a block type, as the content declares it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PropertyDef {
    pub name: String,
    /// The values in canonical order (an index into this list is the value's number).
    pub values: Vec<String>,
}

/// One block type, as the content declares it: its name (`namespace:path`), its properties
/// sorted by name, the value number of each in its default state, and how keys of older
/// packs resolve to it (step B1-4): the block names it replaces (`aliases`) and removed
/// values mapped to current ones (`value_aliases`). The registry only keeps the aliases for
/// the resolution (`game_content::assign_block_ids`); it never reads them.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct BlockTypeDef {
    pub name: String,
    pub properties: Vec<PropertyDef>,
    pub default: Vec<u16>,
    pub aliases: Vec<String>,
    pub value_aliases: Vec<ValueAlias>,
    /// What the block needs to stand (the `requires_support` component, step B1-10).
    pub support: Support,
    /// The connection group (`namespace:name`) of the `connects` component, if any: blocks of
    /// one group connect to each other (fences, walls; their shapes come with B3).
    pub connects: Option<String>,
    /// Each state's shapes (ADR 0034, step B3-1a), in state index order; empty for a type
    /// that declares none: its states keep the meaning of their flags
    /// ([`StateShapes::of_flags`]).
    pub shapes: Vec<StateShapes>,
}

/// What a block needs to stand (ADR 0033, step B1-10): checked when it is placed (shared,
/// predicted) and when its support changes (the server breaks it). The snapshot carries it as
/// one byte (`as u8`); a new variant is appended.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Support {
    /// Stands anywhere.
    #[default]
    None = 0,
    /// Needs a `SOLID` block right below it (a flower, a snow layer, a floor torch).
    Below = 1,
}

impl Support {
    /// The support of byte `byte`, if it names one.
    #[must_use]
    pub const fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            0 => Some(Self::None),
            1 => Some(Self::Below),
            _ => None,
        }
    }
}

/// A removed value of a property and the current value its keys resolve to.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ValueAlias {
    pub property: String,
    pub from: String,
    pub to: String,
}

/// The state a row of a world's table names: its type and its state index there.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RowState {
    pub block: BlockType,
    pub index: u16,
}

impl BlockTypeDef {
    /// The state key of every state, in state index order (the last property fastest):
    /// `ns:path` for a block without properties, else `ns:path[a=x,b=y]`.
    pub fn state_keys(&self) -> Vec<String> {
        let mut lists = vec![String::new()];
        for property in &self.properties {
            lists = lists
                .iter()
                .flat_map(|prefix| {
                    property.values.iter().map(move |value| {
                        let separator = if prefix.is_empty() { "" } else { "," };
                        format!("{prefix}{separator}{}={value}", property.name)
                    })
                })
                .collect();
        }
        lists
            .into_iter()
            .map(|list| {
                if list.is_empty() {
                    self.name.clone()
                } else {
                    format!("{}[{list}]", self.name)
                }
            })
            .collect()
    }
}

/// Why a block type definition is refused.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum TypeError {
    #[error("block type {0:?}: invalid name")]
    InvalidName(String),
    #[error("block type {0:?} is defined twice")]
    Duplicate(String),
    #[error("block type {0:?}: more than {MAX_PROPERTIES} properties")]
    TooManyProperties(String),
    #[error("block type {name:?}: property {property:?} is invalid, unsorted or repeated")]
    InvalidProperty { name: String, property: String },
    #[error(
        "block type {name:?}: property {property:?} has fewer than two values, a repeated or invalid one"
    )]
    InvalidValues { name: String, property: String },
    #[error("block type {0:?}: more than {MAX_STATES_PER_BLOCK} states")]
    TooManyStates(String),
    #[error("block type {0:?}: its default does not name a value of each property")]
    InvalidDefault(String),
    #[error("more than 65536 block types")]
    TooManyTypes,
    #[error("a block type's name, property or value of {len} bytes exceeds {MAX_BLOCK_NAME_LEN}")]
    TextTooLong { len: usize },
    #[error("block type {0:?}: its connection group is not a `namespace:name` id")]
    InvalidGroup(String),
    #[error("block type {0:?}: its shapes are not one per state")]
    ShapeCount(String),
    #[error("block type {0:?}: an occlusion names a face past the sixth")]
    BadOcclusion(String),
}

/// A block type's tables.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct TypeEntry {
    pub(super) name: String,
    pub(super) properties: Vec<PropertyDef>,
    /// Per property: the product of the later properties' value counts.
    pub(super) strides: Vec<u16>,
    pub(super) default: u16,
    /// Per state index: its canonical id (the smallest id of the state).
    pub(super) states: Vec<BlockId>,
    pub(super) aliases: Vec<String>,
    pub(super) value_aliases: Vec<ValueAlias>,
    pub(super) support: Support,
    pub(super) connects: Option<String>,
    /// As declared (empty: the flags' meaning).
    pub(super) shapes: Vec<StateShapes>,
    /// Per state index, its set in the registry's shape tables (filled with the registry's,
    /// empty while `shapes` is).
    pub(super) state_sets: Vec<u16>,
}

impl TypeEntry {
    /// Checks `def` and computes its strides and default index; `states` is filled by the
    /// registry.
    pub(super) fn new(def: BlockTypeDef) -> Result<Self, TypeError> {
        // Every text of the type within `MAX_BLOCK_NAME_LEN` first (each is a part of a state
        // key, itself within it), so no error below carries a long text (a hostile snapshot's).
        let longest = def
            .properties
            .iter()
            .flat_map(|property| std::iter::once(&property.name).chain(&property.values))
            .chain(std::iter::once(&def.name))
            .chain(def.connects.as_ref())
            .map(String::len)
            .max()
            .unwrap_or(0);
        if longest > MAX_BLOCK_NAME_LEN {
            return Err(TypeError::TextTooLong { len: longest });
        }
        let name = def.name;
        if !is_valid_name(&name) {
            return Err(TypeError::InvalidName(name));
        }
        if def
            .connects
            .as_deref()
            .is_some_and(|group| !is_valid_name(group))
        {
            return Err(TypeError::InvalidGroup(name));
        }
        if def.properties.len() > MAX_PROPERTIES {
            return Err(TypeError::TooManyProperties(name));
        }
        // The count first, with `checked_mul`, before any table is sized from it: a hostile
        // pack's 16 properties of 64 values never expands.
        let mut count: usize = 1;
        for (index, property) in def.properties.iter().enumerate() {
            let sorted = index == 0
                || def
                    .properties
                    .get(index - 1)
                    .is_some_and(|before| before.name < property.name);
            if !is_valid_name_part(&property.name) || !sorted {
                return Err(TypeError::InvalidProperty {
                    property: property.name.clone(),
                    name,
                });
            }
            let mut values: Vec<&str> = property.values.iter().map(String::as_str).collect();
            values.sort_unstable();
            values.dedup();
            // At least two values (step B1-5): a property of one value adds no state, and
            // with two or more the values of a type never outnumber its states, which bounds
            // what a snapshot decoder allocates (`game_content::snapshot`).
            let valid = property.values.len() >= 2
                && values.len() == property.values.len()
                && property
                    .values
                    .iter()
                    .all(|value| is_valid_name_part(value));
            if !valid {
                return Err(TypeError::InvalidValues {
                    property: property.name.clone(),
                    name,
                });
            }
            count = count
                .checked_mul(property.values.len())
                .filter(|count| *count <= MAX_STATES_PER_BLOCK)
                .ok_or_else(|| TypeError::TooManyStates(name.clone()))?;
        }
        let mut strides = vec![0u16; def.properties.len()];
        let mut stride: u16 = 1;
        for (index, property) in def.properties.iter().enumerate().rev() {
            // At most 64 states: every product fits in u16.
            if let Some(slot) = strides.get_mut(index) {
                *slot = stride;
            }
            stride =
                stride.saturating_mul(u16::try_from(property.values.len()).unwrap_or(u16::MAX));
        }
        let default_ok = def.default.len() == def.properties.len()
            && def
                .default
                .iter()
                .zip(&def.properties)
                .all(|(value, property)| usize::from(*value) < property.values.len());
        if !default_ok {
            return Err(TypeError::InvalidDefault(name));
        }
        let default = def
            .default
            .iter()
            .zip(&strides)
            .map(|(value, stride)| value * stride)
            .sum();
        if !def.shapes.is_empty() && def.shapes.len() != count {
            return Err(TypeError::ShapeCount(name));
        }
        if def
            .shapes
            .iter()
            .any(|shapes| shapes.occludes & !ALL_FACES != 0)
        {
            return Err(TypeError::BadOcclusion(name));
        }
        Ok(Self {
            name,
            properties: def.properties,
            strides,
            default,
            states: Vec::with_capacity(count),
            aliases: def.aliases,
            value_aliases: def.value_aliases,
            support: def.support,
            connects: def.connects,
            // Each face support in its one form: two contents that mean the same are equal.
            shapes: def
                .shapes
                .into_iter()
                .map(StateShapes::normalized)
                .collect(),
            state_sets: Vec::new(),
        })
    }

    /// The definition back (its default as value numbers).
    pub(super) fn def(&self) -> BlockTypeDef {
        let default = (0..self.properties.len())
            .filter_map(|slot| u8::try_from(slot).ok())
            .filter_map(|slot| self.value(self.default, PropertyId(slot)))
            .collect();
        BlockTypeDef {
            name: self.name.clone(),
            properties: self.properties.clone(),
            default,
            aliases: self.aliases.clone(),
            value_aliases: self.value_aliases.clone(),
            support: self.support,
            connects: self.connects.clone(),
            shapes: self.shapes.clone(),
        }
    }

    /// The number of states (the product of the value counts).
    pub(super) fn state_count(&self) -> usize {
        self.properties
            .iter()
            .map(|property| property.values.len())
            .product()
    }

    /// The state index named by `key`'s properties, if they are exactly this type's (every
    /// property, each with one of its values).
    pub(super) fn index_of(&self, properties: &[(String, String)]) -> Option<u16> {
        if properties.len() != self.properties.len() {
            return None;
        }
        let mut index = 0u16;
        for ((name, value), (property, stride)) in properties
            .iter()
            .zip(self.properties.iter().zip(&self.strides))
        {
            if *name != property.name {
                return None;
            }
            let number = property.values.iter().position(|known| known == value)?;
            index += u16::try_from(number).ok()? * stride;
        }
        Some(index)
    }

    /// The value number of property `property` in state `index`.
    pub(super) fn value(&self, index: u16, property: PropertyId) -> Option<u16> {
        let slot = usize::from(property.0);
        let stride = *self.strides.get(slot)?;
        let count = u16::try_from(self.properties.get(slot)?.values.len()).ok()?;
        Some(index / stride % count)
    }

    /// State `index` with property `property` set to value number `value`.
    pub(super) fn with_value(&self, index: u16, property: PropertyId, value: u16) -> Option<u16> {
        let slot = usize::from(property.0);
        let count = u16::try_from(self.properties.get(slot)?.values.len()).ok()?;
        if value >= count {
            return None;
        }
        let stride = *self.strides.get(slot)?;
        let current = self.value(index, property)?;
        Some(index - current * stride + value * stride)
    }
}

/// Where a world id sits: its type and its state index there.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct StateRef {
    pub(super) block: BlockType,
    pub(super) index: u16,
}

#[cfg(test)]
mod tests;
