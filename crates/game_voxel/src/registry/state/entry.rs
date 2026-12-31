//! A block type as the registry keeps it: checked, its shapes interned, each value of a state read
//! from its index.

use super::{
    BlockType, BlockTypeDef, Branching, MAX_JOINS, MAX_STATES_PER_BLOCK, PropertyAlias,
    PropertyDef, PropertyId, Remains, TypeError, ValueAlias,
};
use crate::emission::{Dampening, Emission};
use crate::fluid::FluidMotion;
use crate::interact::Interact;
use crate::mining::Mining;
use crate::motion::Motion;
use crate::registry::multi_cell::{PART, Parts};
use crate::registry::signal::SignalShape;
use crate::registry::{
    BlockId, MAX_BLOCK_NAME_LEN, MAX_PROPERTIES, is_valid_name, is_valid_name_part,
};
use crate::shape::{ALL_FACES, CONNECTION_VARIANTS, CornerShapes, StateShapes};
use crate::surface::{Climb, Surface};

/// The properties traits generate and the engine reads its own way: no press writes one.
const TRAITS: [&str; 9] = [
    "facing",
    "rotation",
    "axis",
    "half",
    "mount",
    "half_cell",
    "radius",
    "placed",
    PART,
];

/// A block type's tables.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(in crate::registry) struct TypeEntry {
    pub(in crate::registry) name: String,
    pub(in crate::registry) properties: Vec<PropertyDef>,
    /// Per property: the product of the later properties' value counts.
    pub(in crate::registry) strides: Vec<u16>,
    /// The property named `half`, by its place, read for each block that forms corners.
    pub(in crate::registry) half: Option<PropertyId>,
    pub(in crate::registry) default: u16,
    /// Per state index: its canonical id (the smallest id of the state).
    pub(in crate::registry) states: Vec<BlockId>,
    pub(in crate::registry) aliases: Vec<String>,
    pub(in crate::registry) property_aliases: Vec<PropertyAlias>,
    pub(in crate::registry) value_aliases: Vec<ValueAlias>,
    pub(in crate::registry) connects: Option<String>,
    pub(in crate::registry) support_on: Vec<String>,
    /// `support_on` resolved, sorted (filled once every type is known).
    pub(in crate::registry) support_types: Vec<BlockType>,
    /// The block tags `support_on` names (`#ns:tag`, ADR 0040), as indexes into the
    /// registry's tag table, sorted: never expanded into `support_types`, so a hostile
    /// snapshot of many types naming one large tag costs no more than the tag itself.
    pub(in crate::registry) support_tags: Vec<u16>,
    /// As declared (empty: the flags' meaning).
    pub(in crate::registry) shapes: Vec<StateShapes>,
    /// Per state index, its set in the registry's shape tables (filled with the registry's,
    /// empty while `shapes` is).
    pub(in crate::registry) state_sets: Vec<u16>,
    /// As declared (empty: no corners).
    pub(in crate::registry) corners: Vec<[CornerShapes; 4]>,
    /// Per state index and corner, its collision and selection shapes' indexes in the
    /// registry's shape tables (filled with them).
    pub(in crate::registry) corner_shapes: Vec<[[u16; 2]; 4]>,
    /// As declared (empty: no connections).
    pub(in crate::registry) connections: Vec<[CornerShapes; CONNECTION_VARIANTS]>,
    /// Per state index and mask, its collision and selection shapes' indexes.
    pub(in crate::registry) connection_shapes: Vec<[[u16; 2]; CONNECTION_VARIANTS]>,
    pub(in crate::registry) connects_full_faces: bool,
    pub(in crate::registry) connects_vertically: bool,
    pub(in crate::registry) swing: Option<u8>,
    pub(in crate::registry) joins: Vec<String>,
    /// As declared, empty when no state emits (equal meanings are equal values).
    pub(in crate::registry) light: Vec<Emission>,
    pub(in crate::registry) sky_cap: Option<u8>,
    /// As declared, empty when no state takes any.
    pub(in crate::registry) dampens: Vec<Dampening>,
    pub(in crate::registry) branching: Option<Branching>,
    pub(in crate::registry) fluid: Option<FluidMotion>,
    pub(in crate::registry) holds_fluid: bool,
    /// As declared, empty when every state is ordinary ground.
    pub(in crate::registry) surface: Vec<Surface>,
    /// As declared, empty when no state is climbed.
    pub(in crate::registry) climb: Vec<Option<Climb>>,
    /// As declared, empty when no state moves a body.
    pub(in crate::registry) motion: Vec<Motion>,
    pub(in crate::registry) interact: Option<Interact>,
    pub(in crate::registry) remains: Option<Remains>,
    pub(in crate::registry) mining: Option<Mining>,
    pub(in crate::registry) signal: Option<SignalShape>,
    pub(in crate::registry) parts: Option<Parts>,
}

impl TypeEntry {
    /// Checks `def` and computes its strides and default index; `states` is filled by the
    /// registry.
    pub(in crate::registry) fn new(def: BlockTypeDef) -> Result<Self, TypeError> {
        // Every text of the type within `MAX_BLOCK_NAME_LEN` first (each is a part of a state
        // key, itself within it), so no error below carries a long text (a hostile snapshot's).
        let longest = def
            .properties
            .iter()
            .flat_map(|property| std::iter::once(&property.name).chain(&property.values))
            .chain(std::iter::once(&def.name))
            .chain(def.connects.as_ref())
            .chain(&def.support_on)
            .chain(&def.joins)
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
        // Sorted and each once (one encoding per list), each a block name or `#` and a tag's.
        if !def
            .support_on
            .iter()
            .all(|other| is_valid_name(other.strip_prefix('#').unwrap_or(other)))
            || def.support_on.windows(2).any(|pair| pair[0] >= pair[1])
        {
            return Err(TypeError::InvalidSupportBlocks(name));
        }
        if def.properties.len() > MAX_PROPERTIES {
            return Err(TypeError::TooManyProperties(name));
        }
        // ADR 0041: a swung property of three values (closed, toward the front, toward the
        // back), on a block with the four-valued `facing` its sides are read from.
        if !def.joins.is_empty() {
            let faced = def
                .properties
                .iter()
                .any(|property| property.name == "facing" && property.values.len() == 4);
            let sorted = def.joins.windows(2).all(|pair| pair[0] < pair[1]);
            if !faced
                || !sorted
                || def.joins.len() > MAX_JOINS
                || !def.joins.iter().all(|group| is_valid_name(group))
            {
                return Err(TypeError::BadJoins(name));
            }
        }
        if let Some(index) = def.swing {
            // Never a trait's reserved property (the loader's rule: a swing names a declared
            // one), beside the horizontal facing the engine reads the sides from.
            let swung = def
                .properties
                .get(usize::from(index))
                .is_some_and(|property| {
                    property.values.len() == 3 && !TRAITS.contains(&property.name.as_str())
                });
            let faced = def.properties.iter().any(|property| {
                property.name == "facing" && property.values == ["north", "east", "south", "west"]
            });
            if !swung || !faced {
                return Err(TypeError::BadSwing(name));
            }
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
            // At least two values: a property of one value adds no state, and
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
            // At most 256 states: every product fits in u16.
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
        if !def.corners.is_empty() && def.corners.len() != count {
            return Err(TypeError::CornerCount(name));
        }
        if !def.light.is_empty() && def.light.len() != count {
            return Err(TypeError::LightCount(name));
        }
        if def
            .sky_cap
            .is_some_and(|cap| !(1..crate::emission::MAX_LIGHT_LEVEL).contains(&cap))
        {
            return Err(TypeError::BadSkyCap(name));
        }
        if !def.dampens.is_empty() && def.dampens.len() != count {
            return Err(TypeError::DampeningCount(name));
        }
        if !def.connections.is_empty()
            && (def.connections.len() != count || def.connects.is_none() || !def.corners.is_empty())
        {
            return Err(TypeError::BadConnections(name));
        }
        if def.connects_vertically && def.connections.is_empty() {
            return Err(TypeError::BadConnections(name));
        }
        if let Some(branching) = &def.branching {
            let radii_valid = branching.radii.len() == count
                && branching
                    .radii
                    .iter()
                    .all(|&r| (1..=crate::shape::MAX_BRANCH_RADIUS).contains(&r));
            if !radii_valid
                || !(1..=crate::shape::MAX_BRANCH_RADIUS + 1).contains(&branching.solid_from)
                || !def.corners.is_empty()
                || !def.connections.is_empty()
            {
                return Err(TypeError::BadBranching(name));
            }
        }
        if let Some(motion) = &def.fluid {
            let property = |name: &str, values: &[&str]| {
                def.properties.iter().any(|property| {
                    property.name == name
                        && property.values.len() == values.len()
                        && property.values.iter().zip(values).all(|(a, b)| a == b)
                })
            };
            let levels = ["0", "1", "2", "3", "4", "5", "6", "7"];
            if !motion.is_valid()
                || !property(crate::fluid::FLUID_LEVEL, &levels)
                || !property(crate::fluid::FLUID_FALLING, &["false", "true"])
                || !def.shapes.is_empty()
                || !def.corners.is_empty()
                || !def.connections.is_empty()
                || def.branching.is_some()
                || def.holds_fluid
                // ADR 0051: a fluid's `motion` moves a body in it; a surface would be a second
                // source of movement for one cell.
                || def.surface.iter().any(|surface| !surface.is_default())
                || def.climb.iter().any(Option::is_some)
                || def.motion.iter().any(|motion| !motion.is_none())
            {
                return Err(TypeError::BadFluid(name));
            }
        }
        if (!def.surface.is_empty() && def.surface.len() != count)
            || def.surface.iter().any(|surface| !surface.is_valid())
        {
            return Err(TypeError::BadSurface(name));
        }
        if (!def.climb.is_empty() && def.climb.len() != count)
            || def.climb.iter().flatten().any(|climb| !climb.is_valid())
        {
            return Err(TypeError::BadClimb(name));
        }
        if (!def.motion.is_empty() && def.motion.len() != count)
            || def.motion.iter().any(|motion| !motion.is_valid())
        {
            return Err(TypeError::BadMotion(name));
        }
        if let Some(interact) = &def.interact {
            let values = def
                .properties
                .get(usize::from(interact.property))
                .filter(|property| !TRAITS.contains(&property.name.as_str()))
                .map_or(0, |property| property.values.len());
            let changes = interact.next.iter().enumerate().all(|(from, to)| {
                to.is_none_or(|to| usize::from(to) != from && usize::from(to) < values)
            });
            // A press that changes nothing has no table at all.
            let bad_table = if interact.property == Interact::NO_PROPERTY {
                !interact.next.is_empty()
            } else {
                interact.next.len() != values
                    || !changes
                    || interact.next.iter().all(Option::is_none)
            };
            if def.swing.is_some()
                || bad_table
                || (!interact.faces.is_empty() && interact.faces.len() != count)
                || interact.faces.iter().any(|faces| faces & !ALL_FACES != 0)
            {
                return Err(TypeError::BadInteract(name));
            }
        }
        if def
            .shapes
            .iter()
            .any(|shapes| shapes.occludes & !ALL_FACES != 0)
        {
            return Err(TypeError::BadOcclusion(name));
        }
        if def.mining.as_ref().is_some_and(|mining| !mining.is_valid()) {
            return Err(TypeError::BadMining(name));
        }
        if let Some(signal) = &def.signal
            && (signal.joins.len() != count
                || signal.joins.iter().any(|&sides| sides & !ALL_FACES != 0)
                || !(signal.lies.is_empty() || signal.lies.len() == count))
        {
            return Err(TypeError::BadSignal(name));
        }
        let parts = match def.multi_cell {
            None => None,
            Some(declared) => {
                let alone = def.corners.is_empty()
                    && def.connections.is_empty()
                    && def.branching.is_none()
                    && def.fluid.is_none()
                    && def
                        .properties
                        .iter()
                        .all(|property| property.name != "half_cell");
                let parts = Parts::new(declared, &def.properties, &strides, count, default)
                    .filter(|_| alone);
                if parts.is_none() {
                    return Err(TypeError::BadMultiCell(name));
                }
                parts
            }
        };
        let mut properties = def.properties.iter();
        let half = properties
            .position(|property| property.name == "half")
            .and_then(|index| u8::try_from(index).ok())
            .map(PropertyId);
        Ok(Self {
            name,
            properties: def.properties,
            strides,
            half,
            default,
            states: Vec::with_capacity(count),
            aliases: def.aliases,
            property_aliases: def.property_aliases,
            value_aliases: def.value_aliases,
            connects: def.connects,
            support_on: def.support_on,
            support_types: Vec::new(),
            support_tags: Vec::new(),
            // Each face support in its one form: two contents that mean the same are equal.
            shapes: def
                .shapes
                .into_iter()
                .map(StateShapes::normalized)
                .collect(),
            state_sets: Vec::new(),
            corners: def.corners,
            corner_shapes: Vec::new(),
            connections: def.connections,
            connection_shapes: Vec::new(),
            connects_full_faces: def.connects_full_faces,
            connects_vertically: def.connects_vertically,
            swing: def.swing,
            joins: def.joins,
            light: if def.light.iter().all(|emission| emission.is_none()) {
                Vec::new()
            } else {
                def.light
            },
            sky_cap: def.sky_cap,
            dampens: if def.dampens.iter().all(|dampens| dampens.is_none()) {
                Vec::new()
            } else {
                def.dampens
            },
            branching: def.branching,
            fluid: def.fluid,
            holds_fluid: def.holds_fluid,
            surface: if def.surface.iter().all(Surface::is_default) {
                Vec::new()
            } else {
                def.surface
            },
            climb: if def.climb.iter().all(Option::is_none) {
                Vec::new()
            } else {
                def.climb
            },
            motion: if def.motion.iter().all(Motion::is_none) {
                Vec::new()
            } else {
                def.motion
            },
            interact: def.interact,
            remains: def.remains,
            mining: def.mining,
            signal: def.signal,
            parts,
        })
    }

    /// The definition back (its default as value numbers).
    pub(in crate::registry) fn def(&self) -> BlockTypeDef {
        let default = (0..self.properties.len())
            .filter_map(|slot| u8::try_from(slot).ok())
            .filter_map(|slot| self.value(self.default, PropertyId(slot)))
            .collect();
        BlockTypeDef {
            name: self.name.clone(),
            properties: self.properties.clone(),
            default,
            aliases: self.aliases.clone(),
            property_aliases: self.property_aliases.clone(),
            value_aliases: self.value_aliases.clone(),
            connects: self.connects.clone(),
            support_on: self.support_on.clone(),
            shapes: self.shapes.clone(),
            corners: self.corners.clone(),
            connections: self.connections.clone(),
            connects_full_faces: self.connects_full_faces,
            connects_vertically: self.connects_vertically,
            swing: self.swing,
            joins: self.joins.clone(),
            light: self.light.clone(),
            sky_cap: self.sky_cap,
            dampens: self.dampens.clone(),
            branching: self.branching.clone(),
            fluid: self.fluid,
            holds_fluid: self.holds_fluid,
            surface: self.surface.clone(),
            climb: self.climb.clone(),
            motion: self.motion.clone(),
            interact: self.interact.clone(),
            remains: self.remains.clone(),
            multi_cell: self.parts.as_ref().map(|parts| parts.declared.clone()),
            mining: self.mining.clone(),
            signal: self.signal.clone(),
        }
    }

    /// The number of states (the product of the value counts).
    pub(in crate::registry) fn state_count(&self) -> usize {
        self.properties
            .iter()
            .map(|property| property.values.len())
            .product()
    }

    /// The state index named by `key`'s properties, if they are exactly this type's (every
    /// property, each with one of its values).
    pub(in crate::registry) fn index_of(&self, properties: &[(String, String)]) -> Option<u16> {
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
    pub(in crate::registry) fn value(&self, index: u16, property: PropertyId) -> Option<u16> {
        let slot = usize::from(property.0);
        let stride = *self.strides.get(slot)?;
        let count = u16::try_from(self.properties.get(slot)?.values.len()).ok()?;
        Some(index / stride % count)
    }

    /// State `index` with property `property` set to value number `value`.
    pub(in crate::registry) fn with_value(
        &self,
        index: u16,
        property: PropertyId,
        value: u16,
    ) -> Option<u16> {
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
pub(in crate::registry) struct StateRef {
    pub(in crate::registry) block: BlockType,
    pub(in crate::registry) index: u16,
}
