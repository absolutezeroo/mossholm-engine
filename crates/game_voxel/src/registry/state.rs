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

use super::multi_cell::{MultiCell, PART, Parts};
use super::{BlockId, MAX_BLOCK_NAME_LEN, MAX_PROPERTIES, is_valid_name, is_valid_name_part};
use crate::fluid::FluidMotion;
use crate::interact::Interact;
use crate::light::{Dampening, Emission};
use crate::motion::Motion;
#[cfg(doc)]
use crate::shape::Corner;
use crate::shape::{ALL_FACES, CONNECTION_VARIANTS, CornerShapes, StateShapes};
use crate::surface::{Climb, Surface};

/// The properties traits generate and the engine reads its own way: no press writes one.
const TRAITS: [&str; 8] = [
    "facing",
    "rotation",
    "axis",
    "half",
    "half_cell",
    "radius",
    "placed",
    PART,
];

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
    /// The connection group (`namespace:name`) of the `connects` component, if any: blocks of
    /// one group connect to each other (connected blocks; their shapes come with B3).
    pub connects: Option<String>,
    /// The block types it may stand on, if its `requires_support` names them (`on`, step
    /// B3-5a), sorted and each once; empty: any block offering the needed area. Each names a
    /// type of the registry, or, written `#ns:tag`, a block tag of the registry's table (ADR
    /// 0040), every member of which it may stand on.
    pub support_on: Vec<String>,
    /// Each state's shapes (ADR 0034, step B3-1a), in state index order; empty for a type
    /// that declares none: its states keep the meaning of their flags
    /// ([`StateShapes::of_flags`]).
    pub shapes: Vec<StateShapes>,
    /// Each state's corner variants (step B3-6a, the `corners` component), in state index
    /// order, [`Corner::ALL`]'s order within a state; empty for a type that forms none.
    pub corners: Vec<[CornerShapes; 4]>,
    /// Each state's connected variants (ADR 0034 amendment of 2026-12-19, the `connected`
    /// component), in state index order, one per mask (bit `i` for
    /// `CONNECTION_FACES[i]`); empty for a type that connects to nothing. Needs `connects`.
    pub connections: Vec<[CornerShapes; CONNECTION_VARIANTS]>,
    /// Whether its sides also connect to a neighbour offering a full face (a connected block
    /// against a full block); meaningful with `connections` only.
    pub connects_full_faces: bool,
    /// Whether its connected variants are chosen by the cells below and above it (bit 0 below,
    /// bit 1 above: a tapered stack, the `tapered` component, caves step C7) instead of
    /// its four sides; meaningful with `connections` only.
    pub connects_vertically: bool,
    /// The property an interact swings (ADR 0041, the `swing` component: a gate), by its index
    /// in `properties`: three values, closed then open toward the front then toward the back;
    /// the type also has the reserved horizontal `facing`. `None`: no interaction changes it.
    pub swing: Option<u8>,
    /// The connection groups whose connected blocks join its sides (ADR 0041: a gate between
    /// connected blocks), sorted and each once; its sides are the two horizontal faces across
    /// its four-valued `facing`. Empty: it offers no side.
    pub joins: Vec<String>,
    /// Each state's light (ADR 0042, the `light` component), in state index order; empty for
    /// a type none of whose states emits (the registry keeps it so when every state is dark).
    pub light: Vec<Emission>,
    /// The `sky_cap` component (ADR 0042 amendment of 2026-12-20, light through leaves): sky
    /// light entering any of its cells is at most this level (1 to 14); `None`: no cap.
    pub sky_cap: Option<u8>,
    /// What each state takes from the block light entering it (ADR 0042 amendment of 2026-12-23,
    /// the `dampens` component), in state index order; empty for a type none of whose states
    /// takes any (the registry keeps it so).
    pub dampens: Vec<Dampening>,
    /// The `branching` component (ADR 0034 amendment of 2026-12-21): its states are branches
    /// of a radius, joined to their neighbours of the same type in six directions. `None`: not
    /// branching.
    pub branching: Option<Branching>,
    /// The `fluid` trait (ADR 0047): how the fluid moves a body in it. Its type has the
    /// reserved `fluid_level` (0 to 7) and `fluid_falling` properties. `None`: not a fluid.
    pub fluid: Option<FluidMotion>,
    /// The `holds_fluid` component (ADR 0047): a fluid may share its cells, in each state
    /// whose collision is not the full cube ([`BlockRegistry::holds_fluid`]). Never on a
    /// fluid.
    ///
    /// [`BlockRegistry::holds_fluid`]: crate::BlockRegistry::holds_fluid
    pub holds_fluid: bool,
    /// Each state's movement surface (ADR 0051, the `surface` component), in state index
    /// order; empty for a type all of whose states are ordinary ground (the registry keeps it
    /// so when every state is [`Surface::DEFAULT`]).
    pub surface: Vec<Surface>,
    /// How each state is climbed (ADR 0051, the `climbable` component), in state index order,
    /// `None` for a state that is not; empty for a type no state of which is. Never on a fluid.
    pub climb: Vec<Option<Climb>>,
    /// What each state does to a body's motion (ADR 0051, the `drag`, `carries` and `lift`
    /// components), in state index order; empty for a type no state of which does anything.
    /// Never on a fluid.
    pub motion: Vec<Motion>,
    /// What a press does to its state (ADR 0041, the `interact` component); `None`: nothing.
    /// Never beside a `swing`: one press makes one transition.
    pub interact: Option<Interact>,
    /// What it leaves in its place when it goes (ADR 0033 amendment of 2026-12-23, the `becomes`
    /// component); `None`: nothing, whatever takes it. Never on a fluid.
    pub remains: Option<Remains>,
    /// Where the cells of one of its blocks lie (ADR 0056, the `multi_cell` component); `None`: it
    /// has one. Its type then has the reserved [`PART`](crate::PART) property. Never beside a
    /// `half_cell`, corners, connected variants, branching or a fluid.
    pub multi_cell: Option<MultiCell>,
}

/// What takes a block away, by which it may leave another in its place ([`Remains`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Loss {
    /// A player breaks it.
    Broken = 0,
    /// A fluid washes it away.
    Washed = 1,
    /// What held it is gone.
    Unsupported = 2,
}

/// The blocks a type leaves in its place (ADR 0033 amendment of 2026-12-23).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Remains {
    /// The name of the type left, by [`Loss`]; `None`: nothing. One at least is named.
    pub left: [Option<String>; 3],
    /// Whether what is left keeps the properties both have ([`BlockRegistry::left_by`]); its
    /// default state otherwise.
    ///
    /// [`BlockRegistry::left_by`]: crate::BlockRegistry::left_by
    pub keeps: bool,
}

/// A branching type's branches (ADR 0034 amendment of 2026-12-21).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Branching {
    /// Each state's radius (half-width in sixteenths, 1 to [`MAX_BRANCH_RADIUS`]: 8 the
    /// full cube), in state index order.
    ///
    /// [`MAX_BRANCH_RADIUS`]: crate::MAX_BRANCH_RADIUS
    pub radii: Vec<u8>,
    /// The smallest radius that collides (1 to 9; 9: none does): thinner parts are passed
    /// through (a pack's choice: `solid_from: 3` lets radius 1 and 2 through).
    pub solid_from: u8,
}

/// The most groups a type's sides may join (ADR 0041; the snapshot's bound).
pub const MAX_JOINS: usize = 16;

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
    #[error("block type {0:?}: its corner variants are not one set per state")]
    CornerCount(String),
    #[error(
        "block type {0:?}: its connected variants are not one set per state, or come without \
         a `connects` group or with corners"
    )]
    BadConnections(String),
    #[error("block type {0:?}: an occlusion names a face past the sixth")]
    BadOcclusion(String),
    #[error("block type {0:?}: the blocks it stands on are unsorted, repeated or invalid")]
    InvalidSupportBlocks(String),
    #[error("block type {block:?} stands on {name:?}, which is no block type")]
    UnknownSupportBlock { block: String, name: String },
    /// A block tag of the table is invalid: a bad or repeated name (the table sorted by name),
    /// a member that is no type, members unsorted or repeated (ADR 0040).
    #[error("block tag {0:?}: invalid name or members")]
    InvalidTag(String),
    /// Its joined groups are invalid, unsorted, repeated or too many, or it has no horizontal
    /// `facing` for its sides.
    #[error(
        "block type {0:?}: the groups its sides join are invalid, or it has no horizontal `facing`"
    )]
    BadJoins(String),
    /// Its swung property is not one of three values, or it has no horizontal `facing`.
    #[error(
        "block type {0:?}: its swing names no property of three values beside a horizontal `facing`"
    )]
    BadSwing(String),
    /// Its light lists neither none nor exactly one emission per state (ADR 0042).
    #[error("block type {0:?}: its light does not give one emission per state")]
    LightCount(String),
    /// Its sky cap is not a level from 1 to 14 (15 caps nothing, 0 would block the sky: an
    /// occluding block does that).
    #[error("block type {0:?}: its sky cap is not a level from 1 to 14")]
    BadSkyCap(String),
    /// What it takes from light lists neither none nor exactly one entry per state (ADR 0042
    /// amendment of 2026-12-23).
    #[error("block type {0:?}: its light dampening does not give one entry per state")]
    DampeningCount(String),
    #[error("block type {block:?} stands on tag {tag:?}, which the registry's table lacks")]
    UnknownSupportTag { block: String, tag: String },
    /// Its branching gives not one radius of 1 to 8 per state, a `solid_from` outside 1 to 9,
    /// or comes with corners or connected variants.
    #[error(
        "block type {0:?}: its branching needs one radius of 1 to 8 per state, solid_from 1 to 9, \
         and no corners or connected variants"
    )]
    BadBranching(String),
    /// Its fluid motion is out of range, it lacks the `fluid_level` (0 to 7) or `fluid_falling` property,
    /// or it has shapes, corners, connected variants, branching or `holds_fluid`.
    #[error(
        "block type {0:?}: a fluid needs its motion in range, the `fluid_level` (0 to 7) and \
         `fluid_falling` properties, and no shapes, corners, connected variants, branching \
         nor `holds_fluid`"
    )]
    BadFluid(String),
    /// Its surfaces list neither none nor exactly one per state, or one is out of range
    /// (ADR 0051).
    #[error("block type {0:?}: its surfaces need one in range per state")]
    BadSurface(String),
    /// Its climbs list neither none nor exactly one entry per state, or a speed is out of range
    /// (ADR 0051).
    #[error("block type {0:?}: its climbs need one entry per state, with speeds in range")]
    BadClimb(String),
    /// Its motions list neither none nor exactly one entry per state, or a value is out of range
    /// (ADR 0051).
    #[error("block type {0:?}: its motions need one entry per state, with values in range")]
    BadMotion(String),
    /// Its `interact` names no property of its own, a value it does not have, one it already
    /// holds or no change at all, has a face mask out of range or not one per state, or stands
    /// beside a `swing` (ADR 0041).
    #[error("block type {0:?}: its interact names no change of one of its own properties")]
    BadInteract(String),
    /// What it leaves is no other type of the registry, or a fluid; or it is a fluid itself, or
    /// leaves nothing and says so (ADR 0033 amendment of 2026-12-23).
    #[error("block type {0:?}: what it leaves in its place is no other block type")]
    BadRemains(String),
    /// The cells of its blocks do not fit its `part` property, make no block whose parts touch, or
    /// come on a type whose cells are shared or take a shape of their own (ADR 0056).
    #[error("block type {0:?}: its cells are not one block of 2 to 16 parts that touch")]
    BadMultiCell(String),
}

/// A block tag as the registry keeps it (ADR 0040): only the tags shared code reads (those a
/// type's `support_on` names), each with its member types by name, sorted.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct BlockTagDef {
    /// `namespace:name`.
    pub name: String,
    /// Member block type names, sorted and each once.
    pub members: Vec<String>,
}

/// A block type's tables.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct TypeEntry {
    pub(super) name: String,
    pub(super) properties: Vec<PropertyDef>,
    /// Per property: the product of the later properties' value counts.
    pub(super) strides: Vec<u16>,
    /// The property named `half`, by its place, read for each block that forms corners.
    pub(super) half: Option<PropertyId>,
    pub(super) default: u16,
    /// Per state index: its canonical id (the smallest id of the state).
    pub(super) states: Vec<BlockId>,
    pub(super) aliases: Vec<String>,
    pub(super) value_aliases: Vec<ValueAlias>,
    pub(super) connects: Option<String>,
    pub(super) support_on: Vec<String>,
    /// `support_on` resolved, sorted (filled once every type is known).
    pub(super) support_types: Vec<BlockType>,
    /// The block tags `support_on` names (`#ns:tag`, ADR 0040), as indexes into the
    /// registry's tag table, sorted: never expanded into `support_types`, so a hostile
    /// snapshot of many types naming one large tag costs no more than the tag itself.
    pub(super) support_tags: Vec<u16>,
    /// As declared (empty: the flags' meaning).
    pub(super) shapes: Vec<StateShapes>,
    /// Per state index, its set in the registry's shape tables (filled with the registry's,
    /// empty while `shapes` is).
    pub(super) state_sets: Vec<u16>,
    /// As declared (empty: no corners).
    pub(super) corners: Vec<[CornerShapes; 4]>,
    /// Per state index and corner, its collision and selection shapes' indexes in the
    /// registry's shape tables (filled with them).
    pub(super) corner_shapes: Vec<[[u16; 2]; 4]>,
    /// As declared (empty: no connections).
    pub(super) connections: Vec<[CornerShapes; CONNECTION_VARIANTS]>,
    /// Per state index and mask, its collision and selection shapes' indexes.
    pub(super) connection_shapes: Vec<[[u16; 2]; CONNECTION_VARIANTS]>,
    pub(super) connects_full_faces: bool,
    pub(super) connects_vertically: bool,
    pub(super) swing: Option<u8>,
    pub(super) joins: Vec<String>,
    /// As declared, empty when no state emits (equal meanings are equal values).
    pub(super) light: Vec<Emission>,
    pub(super) sky_cap: Option<u8>,
    /// As declared, empty when no state takes any.
    pub(super) dampens: Vec<Dampening>,
    pub(super) branching: Option<Branching>,
    pub(super) fluid: Option<FluidMotion>,
    pub(super) holds_fluid: bool,
    /// As declared, empty when every state is ordinary ground.
    pub(super) surface: Vec<Surface>,
    /// As declared, empty when no state is climbed.
    pub(super) climb: Vec<Option<Climb>>,
    /// As declared, empty when no state moves a body.
    pub(super) motion: Vec<Motion>,
    pub(super) interact: Option<Interact>,
    pub(super) remains: Option<Remains>,
    pub(super) parts: Option<Parts>,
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
        if !def.corners.is_empty() && def.corners.len() != count {
            return Err(TypeError::CornerCount(name));
        }
        if !def.light.is_empty() && def.light.len() != count {
            return Err(TypeError::LightCount(name));
        }
        if def
            .sky_cap
            .is_some_and(|cap| !(1..crate::light::MAX_LIGHT_LEVEL).contains(&cap))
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
                    .all(|&r| (1..=crate::MAX_BRANCH_RADIUS).contains(&r));
            if !radii_valid
                || !(1..=crate::MAX_BRANCH_RADIUS + 1).contains(&branching.solid_from)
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
                || !property(crate::FLUID_LEVEL, &levels)
                || !property(crate::FLUID_FALLING, &["false", "true"])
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
            if def.swing.is_some()
                || interact.next.len() != values
                || !changes
                || interact.next.iter().all(Option::is_none)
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
            parts,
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
