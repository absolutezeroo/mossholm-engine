//! Block types and their states (ADR 0033): which block a state id belongs to, its
//! properties, its default state, and how to change one property, all from tables built once
//! when the registry is (struct-of-arrays, no string comparison after load).
//!
//! A block type's properties are sorted by name, each with its values in canonical order (the
//! content decides: `false, true`, ascending integers, declared enum order). A state's
//! **index** within its type is `Σ value_i · stride_i`, the last property varying fastest
//! (`stride_i` = the product of the later properties' value counts): Minecraft's order, as
//! Valence computes it. World ids are append-only, so a type's states are not contiguous ids:
//! the arithmetic runs on the index, and `states[index]` gives the state's canonical id.

mod entry;

use super::multi_cell::MultiCell;
use super::signal::SignalShape;
use super::{MAX_BLOCK_NAME_LEN, MAX_PROPERTIES};
use crate::emission::{Dampening, Emission};
use crate::fluid::FluidMotion;
use crate::interact::Interact;
use crate::mining::Mining;
use crate::motion::Motion;
#[cfg(doc)]
use crate::shape::Corner;
use crate::shape::{CONNECTION_VARIANTS, CornerShapes, StateShapes};
use crate::surface::{Climb, Surface};

pub(super) use entry::{StateRef, TypeEntry};

/// Most states one block type may have (ADR 0033 decision 1).
pub const MAX_STATES_PER_BLOCK: usize = 256;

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
/// packs resolve to it: the block names it replaces (`aliases`), former names of its
/// properties (`property_aliases`) and removed values mapped to current ones (`value_aliases`). The registry only keeps the aliases for
/// the resolution (`game_content::blocks::assign_block_ids`); it never reads them.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct BlockTypeDef {
    pub name: String,
    pub properties: Vec<PropertyDef>,
    pub default: Vec<u16>,
    pub aliases: Vec<String>,
    pub property_aliases: Vec<PropertyAlias>,
    pub value_aliases: Vec<ValueAlias>,
    /// The connection group (`namespace:name`) of the `connects` component, if any: blocks of
    /// one group connect to each other (connected blocks; their shapes come with B3).
    pub connects: Option<String>,
    /// The block types it may stand on, if its `requires_support` names them (`on`), sorted and
    /// each once; empty: any block offering the needed area. Each names a
    /// type of the registry, or, written `#ns:tag`, a block tag of the registry's table (ADR
    /// 0040), every member of which it may stand on.
    pub support_on: Vec<String>,
    /// Each state's shapes (ADR 0034), in state index order; empty for a type
    /// that declares none: its states keep the meaning of their flags
    /// ([`StateShapes::of_flags`]).
    pub shapes: Vec<StateShapes>,
    /// Each state's corner variants (the `corners` component), in state index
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
    /// bit 1 above: a tapered stack, the `tapered` component) instead of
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
    /// What each state does to a body's motion (ADR 0051, the `drag`, `carries`, `lift` and `field`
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
    /// has one. Its type then has the reserved [`PART`](crate::registry::PART) property. Never beside a
    /// `half_cell`, corners, connected variants, branching or a fluid.
    pub multi_cell: Option<MultiCell>,
    /// What mining it takes (ADR 0021 and 0023); `None`: it breaks at once.
    pub mining: Option<Mining>,
    /// What it shows of the signals it has a part in (ADR 0075, the `signal` component); `None`: it
    /// has none.
    pub signal: Option<SignalShape>,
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
    /// [`MAX_BRANCH_RADIUS`]: crate::shape::MAX_BRANCH_RADIUS
    pub radii: Vec<u8>,
    /// The smallest radius that collides (1 to 9; 9: none does): thinner parts are passed
    /// through (a pack's choice: `solid_from: 3` lets radius 1 and 2 through).
    pub solid_from: u8,
}

/// The most groups a type's sides may join (ADR 0041; the snapshot's bound).
pub const MAX_JOINS: usize = 16;

/// A former name of a property and the name it has today.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PropertyAlias {
    pub from: String,
    pub to: String,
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
    /// [`Mining::is_valid`] refuses it.
    #[error("block type {0:?}: its mining is out of bounds")]
    BadMining(String),
    /// The sides wires join it by list not one entry per state, or name a seventh side.
    #[error(
        "block type {0:?}: its signal needs one set of sides per state, and one side it lies on for each or none"
    )]
    BadSignal(String),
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

#[cfg(test)]
mod tests;
