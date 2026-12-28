//! Block properties (ADR 0033): the `properties` and `default` fields of a block
//! file, checked (every error collected) and expanded into the block's type for the registry.
//!
//! ```ron
//! // content/<pack>/blocks/<block>.ron
//! (
//!     color: (90, 90, 90),
//!     properties: {
//!         "facing": enum(["north", "east", "south", "west"]),
//!         "lit": bool,
//!         "age": int(0, 3),
//!     },
//!     default: { "facing": "north" },
//! )
//! ```
//!
//! Values in canonical order: `false, true` for a `bool`, ascending for an `int(min, max)`
//! (inclusive), declared order for an `enum`. A property missing from `default` takes its
//! first value. Names and values are `[a-z0-9_]+`, at most 16 properties and 256 states per
//! block (the count is checked with `checked_mul` before anything is expanded).

use game_voxel::registry::{
    BlockTypeDef, MAX_BLOCK_NAME_LEN, MAX_STATES_PER_BLOCK, PropertyDef, is_valid_name_part,
};
use serde::Deserialize;

use super::BlockEntry;
use crate::ContentError;

/// One property's kind, as written in a block file.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PropertyKind {
    Bool,
    /// Every integer from the first to the second, inclusive.
    Int(u8, u8),
    /// These values, in this order.
    Enum(Vec<String>),
}

impl PropertyKind {
    /// The number of values, without building them (an `int` range is counted).
    fn count(&self) -> usize {
        match self {
            Self::Bool => 2,
            Self::Int(min, max) => usize::from(*max).saturating_sub(usize::from(*min)) + 1,
            Self::Enum(values) => values.len(),
        }
    }

    /// The values in canonical order.
    pub(super) fn values(&self) -> Vec<String> {
        match self {
            Self::Bool => vec!["false".to_owned(), "true".to_owned()],
            Self::Int(min, max) => (*min..=*max).map(|value| value.to_string()).collect(),
            Self::Enum(values) => values.clone(),
        }
    }
}

/// The type of `block` from its `properties`, `default` and aliases, or every error found.
pub(super) fn block_type(block: &BlockEntry) -> Result<BlockTypeDef, Vec<ContentError>> {
    // The file's properties and those its traits generate.
    let (properties, default) = (
        super::components::all_properties(block),
        super::components::all_defaults(block),
    );
    let (name, properties, default) = (block.name.as_str(), &properties, &default);
    let mut errors = Vec::new();
    let invalid = |property: &str, reason: &'static str| ContentError::InvalidProperty {
        block: name.to_owned(),
        property: property.to_owned(),
        reason,
    };
    // Counted before anything is expanded. Past the 16 properties a type may have, the states are too many as well:
    // every property has two values or more (checked below).
    let mut states: usize = 1;
    for (property, kind) in properties {
        if !is_valid_name_part(property) {
            errors.push(invalid(property, "its name is not `[a-z0-9_]+`"));
        }
        match kind {
            PropertyKind::Int(min, max) if min >= max => {
                errors.push(invalid(property, "its range has fewer than two values"));
            }
            PropertyKind::Enum(values) => {
                if values.len() < 2 {
                    errors.push(invalid(property, "it has fewer than two values"));
                }
                if values.iter().any(|value| !is_valid_name_part(value)) {
                    errors.push(invalid(property, "a value is not `[a-z0-9_]+`"));
                }
                let mut sorted: Vec<&String> = values.iter().collect();
                sorted.sort_unstable();
                sorted.dedup();
                if sorted.len() != values.len() {
                    errors.push(invalid(property, "a value is listed twice"));
                }
            }
            PropertyKind::Bool | PropertyKind::Int(..) => {}
        }
        states = states.saturating_mul(kind.count().max(1));
    }
    if states > MAX_STATES_PER_BLOCK {
        errors.push(ContentError::TooManyStates {
            block: name.to_owned(),
            states,
            properties: properties
                .iter()
                .map(|(property, kind)| (property.clone(), kind.count()))
                .collect(),
        });
    }
    for (property, value) in default {
        match properties.get(property) {
            None => errors.push(ContentError::InvalidDefault {
                block: name.to_owned(),
                property: property.clone(),
                reason: "the block has no such property",
            }),
            Some(kind) if !kind.values().contains(value) => {
                errors.push(ContentError::InvalidDefault {
                    block: name.to_owned(),
                    property: property.clone(),
                    reason: "not one of the property's values",
                });
            }
            Some(_) => {}
        }
    }
    // Property aliases: a former name of a property going to a current one.
    let mut property_aliases = Vec::new();
    for (from, to) in &block.property_aliases {
        let reason = if !properties.contains_key(to) {
            "it is the former name of no property the block has"
        } else if properties.contains_key(from) {
            "it is a property of the block, and a former name of another"
        } else if !is_valid_name_part(from) {
            "its former name is not `[a-z0-9_]+`"
        } else {
            property_aliases.push(game_voxel::registry::PropertyAlias {
                from: from.clone(),
                to: to.clone(),
            });
            continue;
        };
        errors.push(invalid(from, reason));
    }
    // Value aliases: a removed value of a property going to a current one.
    let mut value_aliases = Vec::new();
    for (property, map) in &block.value_aliases {
        for (from, to) in map {
            let reason = match properties.get(property) {
                None => Some("the block has no such property"),
                Some(kind) => {
                    let values = kind.values();
                    if !values.contains(to) {
                        Some("its target is not one of the property's values")
                    } else if values.contains(from) || !is_valid_name_part(from) {
                        Some("its source is a current value, or not `[a-z0-9_]+`")
                    } else {
                        None
                    }
                }
            };
            match reason {
                Some(reason) => errors.push(ContentError::InvalidProperty {
                    block: name.to_owned(),
                    property: property.clone(),
                    reason,
                }),
                None => value_aliases.push(game_voxel::registry::ValueAlias {
                    property: property.clone(),
                    from: from.clone(),
                    to: to.clone(),
                }),
            }
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    // Checked above: at most 256 states, every value valid.
    let mut definitions = Vec::with_capacity(properties.len());
    let mut default_numbers = Vec::with_capacity(properties.len());
    for (property, kind) in properties {
        let values = kind.values();
        let number = default
            .get(property)
            .and_then(|value| values.iter().position(|known| known == value))
            .unwrap_or(0);
        default_numbers.push(u16::try_from(number).unwrap_or(0));
        definitions.push(PropertyDef {
            name: property.clone(),
            values,
        });
    }
    let connects = super::components::type_connects(block);
    let support_on = super::components::type_support_on(block);
    let def = BlockTypeDef {
        name: name.to_owned(),
        properties: definitions,
        default: default_numbers,
        aliases: block.aliases.clone(),
        property_aliases,
        value_aliases,
        connects,
        support_on,
        shapes: Vec::new(),
        corners: Vec::new(),
        connections: Vec::new(),
        connects_full_faces: false,
        connects_vertically: false,
        swing: None,
        joins: Vec::new(),
        light: Vec::new(),
        sky_cap: None,
        dampens: Vec::new(),
        branching: None,
        fluid: None,
        holds_fluid: false,
        surface: Vec::new(),
        climb: Vec::new(),
        motion: Vec::new(),
        interact: None,
        remains: None,
        multi_cell: None,
        mining: block.mining.clone(),
        signal: None,
    };
    if let Some(key) = def
        .state_keys()
        .into_iter()
        .find(|key| key.len() > MAX_BLOCK_NAME_LEN)
    {
        return Err(vec![ContentError::StateNameTooLong {
            block: name.to_owned(),
            len: key.len(),
            key,
        }]);
    }
    // ADR 0041: the property an interact swings.
    let swing = super::components::type_swing(block, &def.properties)?;
    let interact = super::components::type_interact(block, &def)?;
    let joins = super::components::type_joins(block)?;
    // ADR 0042: each state's light.
    let light = super::components::type_light(block, &def);
    let dampens = super::components::type_dampens(block, &def);
    // The states' shapes, once the states are known.
    let compiled = super::shapes::compile(block, &def)?;
    Ok(BlockTypeDef {
        shapes: compiled.shapes,
        corners: compiled.corners,
        connections: compiled.connections,
        connects_full_faces: super::components::type_connects_full_faces(block),
        connects_vertically: super::components::type_tapered(block),
        swing,
        interact,
        joins,
        light,
        sky_cap: super::components::type_sky_cap(block),
        dampens,
        // Each state's radius, from its `radius` value.
        branching: super::components::type_branching(block, &def),
        // ADR 0047: how the fluid moves a body in it.
        fluid: super::components::type_fluid(block),
        holds_fluid: super::components::type_holds_fluid(block),
        // ADR 0051: each state's movement surface.
        surface: super::components::type_surface(block, &def),
        climb: super::components::type_climb(block, &def),
        motion: super::components::type_motion(block, &def),
        // ADR 0033: what it leaves in its place.
        remains: super::components::type_remains(block),
        // ADR 0056: where its parts lie, each state's turned with it.
        multi_cell: super::components::type_multi_cell(block, &def),
        // ADR 0075: where wires are drawn to it.
        signal: super::components::type_signal(block, &def),
        ..def
    })
}

#[cfg(test)]
mod tests;
