//! Block registry: what each `BlockId` *is*, loaded from content packs instead of hard-coded
//! (report "Modular content and voxel mods", ADR 0009).
//!
//! A block state has three identities: its state key (`ns:block`, or `ns:block[axis=y]` once
//! blocks have properties: ADR 0033, [`StateKey`]; stable on disk and in content files),
//! its `BlockId` (index in this registry), and its flags (looked up by id in flat tables,
//! cheap enough for the mesher and the simulation's inner loops).

use std::collections::BTreeMap;

use crate::chunk::storage::BlockId;
use crate::fluid::FluidState;
use crate::spatial::raycast::Face;

mod behaviour;
mod build;
mod geometry;
mod multi_cell;
mod shapes;
mod signal;
mod state;
mod state_key;

pub use multi_cell::{MAX_PART_DISTANCE, MAX_PARTS, MultiCell, PART};
pub use shapes::{
    EMPTY_SHAPE, FULL_SHAPE, SUPPORT_FULL, SUPPORT_NONE, ShapeSet, ShapeTables, TooManyShapes,
};
pub use signal::{Joined, Link, LinkSet, Links, SignalShape, SignalTable, ways_along};
pub use state::{
    BlockTagDef, BlockType, BlockTypeDef, Branching, Loss, MAX_JOINS, MAX_STATES_PER_BLOCK,
    PropertyAlias, PropertyDef, PropertyId, Remains, RowState, TypeError, ValueAlias,
};
use state::{StateRef, TypeEntry};
pub use state_key::{MAX_PROPERTIES, StateKey, StateKeyError};

/// Name of the block that must be registered first, as `BlockId(0)`.
pub const AIR_NAME: &str = "mossholm:air";

/// Names the air row (id 0) of a world created before the base pack was renamed from `core`
/// to `mossholm` keeps: rows are never rewritten, so such a world still has it at
/// id 0, and its registry (and the snapshot sent to its clients) starts with it.
pub const LEGACY_AIR_NAMES: &[&str] = &["core:air"];

/// Whether `name` may name id 0: [`AIR_NAME`], or a [`LEGACY_AIR_NAMES`] entry.
pub fn is_air_name(name: &str) -> bool {
    name == AIR_NAME || LEGACY_AIR_NAMES.contains(&name)
}

/// Longest block name, in bytes (ADR 0012, amendment of 2026-12-12): checked at pack load and
/// in a registry snapshot, so a hostile snapshot cannot amplify memory through long names.
pub const MAX_BLOCK_NAME_LEN: usize = 96;

/// Most bytes of a registry snapshot's content preimage, decompressed (ADR 0012, amendment of
/// 2026-12-12): a format constant, since lightyear 0.31.0 drops an over-cap message silently
/// (#1815), so both ends must know it. About a hundred times a large modpack's block set
/// (estimate); a world past it needs a chunked transfer, never a larger cap.
pub const MAX_SNAPSHOT_LEN: usize = 4 << 20;

/// Most bytes of a registry snapshot's compressed payload (see [`MAX_SNAPSHOT_LEN`]).
pub const MAX_SNAPSHOT_COMPRESSED_LEN: usize = 4 << 20;

/// Properties the engine needs to know about a block. A bit set rather than bools so a
/// registry snapshot sent to clients stays compact.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct BlockFlags(pub u8);

impl BlockFlags {
    /// Blocks movement (collision) and supports placed blocks.
    pub const SOLID: Self = Self(1 << 0);
    /// Hides the neighbour faces it touches (meshing) and occludes ambient light.
    pub const OPAQUE: Self = Self(1 << 1);
    /// Players may break it.
    pub const BREAKABLE: Self = Self(1 << 2);
    /// Players may place it: only a block's default state (ADR 0033: a placement names the
    /// default state, `placement_state` chooses the state placed).
    pub const PLACEABLE: Self = Self(1 << 3);
    /// Placeholder for an id whose definition is missing (removed pack, unknown id).
    pub const UNKNOWN: Self = Self(1 << 4);
    /// A fluid state (ADR 0047): a state of a type with the `fluid` trait, never solid nor
    /// opaque. Fluid states live in a chunk's fluid layer, never in its block layers.
    pub const LIQUID: Self = Self(1 << 5);
    /// A placed block may take its cell (a thin cover, a low cross block): the `replaceable`
    /// component (ADR 0033).
    pub const REPLACEABLE: Self = Self(1 << 6);
    /// Drawn in the cutout bucket (ADR 0022 stage D, amendment of 2026-12-20: leaves): its
    /// texture's transparent texels are holes. Never with `OPAQUE` (`game_content` refuses it).
    pub const CUTOUT: Self = Self(1 << 7);

    /// What an id without definition behaves like: solid and opaque so nothing falls through
    /// or shows holes, never breakable nor placeable so the original block survives untouched.
    pub const UNKNOWN_BLOCK: Self = Self(Self::SOLID.0 | Self::OPAQUE.0 | Self::UNKNOWN.0);

    /// Every flag bit this build knows. A registry refuses any other bit (a snapshot carrying
    /// one comes from a newer format, which bumps `CONTENT_HASH_VERSION` instead).
    pub const KNOWN: Self = Self(
        Self::SOLID.0
            | Self::OPAQUE.0
            | Self::BREAKABLE.0
            | Self::PLACEABLE.0
            | Self::UNKNOWN.0
            | Self::LIQUID.0
            | Self::REPLACEABLE.0
            | Self::CUTOUT.0,
    );

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// One block definition, as produced by the content loader.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BlockDef {
    /// Namespaced name, `namespace:path`, both parts in `[a-z0-9_]`, e.g. `mymod:block`.
    pub name: String,
    pub flags: BlockFlags,
    /// Map colour, sRGB 0-255: one colour per block for maps and other flat uses; terrain
    /// rendering uses the block's textures instead.
    pub color: [u8; 3],
}

/// One row of a world's block name table (ADR 0009): the `BlockId` this world gave to a
/// block name, for good. The table is the world's id space: the registry of a world lists its
/// rows in id order (`game_content::blocks::assign_block_ids`), and `game_persistence` stores them.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BlockNameRow {
    pub id: BlockId,
    pub name: String,
}

#[derive(Clone, Debug, thiserror::Error, PartialEq, Eq)]
pub enum RegistryError {
    // Names print escaped (`{0:?}`): a snapshot's may come from a hostile server, and the
    // message becomes a disconnection reason and a log line.
    /// A `LIQUID` state that is solid or opaque, or whose type is no fluid, or a state of a
    /// fluid type without `LIQUID` (ADR 0047).
    #[error(
        "block {0:?}: `LIQUID` goes with exactly the states of a fluid type, never solid nor opaque"
    )]
    FluidFlags(String),
    #[error("the first block must be `{AIR_NAME}`, found {0:?}")]
    FirstNotAir(String),
    #[error("the registry is empty: `{AIR_NAME}` is required")]
    Empty,
    #[error("block {0:?} is defined twice")]
    Duplicate(String),
    #[error("invalid block name {0:?}: expected `namespace:path` with `[a-z0-9_]` parts")]
    InvalidName(String),
    /// A state key whose properties are not sorted by name (ADR 0033): a registry holds the
    /// canonical form only, so one state has one key.
    #[error("state key {0:?} does not list its properties sorted by name")]
    NotCanonical(String),
    #[error("{0} blocks exceed the 65536 a `BlockId` can address")]
    TooMany(usize),
    /// The name is cut to its first bytes here: it may come from a hostile snapshot.
    #[error("a block name of {len} bytes (starting {start:?}) exceeds {MAX_BLOCK_NAME_LEN}")]
    NameTooLong { start: String, len: usize },
    #[error("block {name:?} has flag bits {bits:#010b} this build does not know")]
    UnknownFlags { name: String, bits: u8 },
    #[error(transparent)]
    Type(#[from] TypeError),
    /// A key whose block is no declared type and which is no placeholder (`UNKNOWN`), or whose
    /// properties are not exactly its type's.
    #[error("state key {0:?} names no state of a declared block type")]
    NoSuchState(String),
    /// A state of a declared type that no id names.
    #[error("block type {block:?}: its state number {index} has no id")]
    MissingState { block: String, index: u16 },
    #[error("{rows} row states for {ids} ids")]
    RowCount { rows: usize, ids: usize },
    #[error(transparent)]
    Shapes(#[from] TooManyShapes),
}

/// Blocks indexed by `BlockId`. Built once at load; immutable afterwards, so the simulation
/// can hold it as a shared resource and client and server can compare it by hash.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BlockRegistry {
    names: Vec<String>,
    flags: Vec<BlockFlags>,
    colors: Vec<[u8; 3]>,
    /// Key → id, for [`BlockRegistry::id_of`] (a linear scan before).
    index: BTreeMap<String, BlockId>,
    /// Block types, empty in an untyped registry ([`BlockRegistry::new`]).
    types: Vec<TypeEntry>,
    /// Type name → type.
    type_index: BTreeMap<String, BlockType>,
    /// Per id: its type and state index; `None` for a placeholder or an untyped registry.
    state_of: Vec<Option<StateRef>>,
    /// Per id: the fluid state it is ([`BlockRegistry::fluid`]), read for every cell of a fluid by
    /// the meshers and the flow, never by the properties' names. Empty without a fluid type.
    fluid_of: Vec<Option<FluidState>>,
    /// Per id: the face its block faces ([`BlockRegistry::front_face`]). Empty in an untyped
    /// registry.
    front_of: Vec<Option<Face>>,
    /// Every state's shapes, deduplicated (ADR 0034).
    shape_tables: ShapeTables,
    /// Per id: its set in `shape_tables`.
    shape_set_of: Vec<u16>,
    /// The block tags shared code reads (ADR 0040), sorted by name.
    tags: Vec<BlockTagDef>,
    /// Each tag's member types, sorted (`tags`' order): one copy per tag, read by every type
    /// naming it.
    tag_members: Vec<Vec<BlockType>>,
    /// How far the lifts reach in each direction, `None` when no state moves bodies
    /// ([`BlockRegistry::motion_reach`]).
    motion_reach: Option<[u8; 6]>,
    /// Per id: what it shows of signals ([`BlockRegistry::signal_table`]).
    signals: SignalTable,
}

impl BlockRegistry {
    pub fn len(&self) -> usize {
        self.names.len()
    }

    /// The block type of `id` (`None`: a placeholder, an id past the end, or an untyped
    /// registry).
    pub fn block_type(&self, id: BlockId) -> Option<BlockType> {
        self.state_ref(id).map(|state| state.block)
    }

    fn state_ref(&self, id: BlockId) -> Option<StateRef> {
        self.state_of.get(usize::from(id.0)).copied().flatten()
    }

    fn entry(&self, block: BlockType) -> Option<&TypeEntry> {
        self.types.get(usize::from(block.0))
    }

    /// The type named `name` (`namespace:path`).
    pub fn type_of(&self, name: &str) -> Option<BlockType> {
        self.type_index.get(name).copied()
    }

    /// The name of type `block`.
    pub fn type_name(&self, block: BlockType) -> Option<&str> {
        self.entry(block).map(|entry| entry.name.as_str())
    }

    /// The properties of type `block`, sorted by name (empty for an unknown type).
    pub fn properties(&self, block: BlockType) -> &[PropertyDef] {
        self.entry(block)
            .map_or(&[], |entry| entry.properties.as_slice())
    }

    /// The property named `name` of type `block`.
    pub fn property_id(&self, block: BlockType, name: &str) -> Option<PropertyId> {
        let index = self
            .properties(block)
            .iter()
            .position(|property| property.name == name)?;
        u8::try_from(index).ok().map(PropertyId)
    }

    /// The canonical key of the state `id` names (`ns:path[a=x,b=y]`), whatever key its row
    /// stores (an alias, or a bare name resolved to a default); `None` as for
    /// [`BlockRegistry::block_type`].
    pub fn state_key(&self, id: BlockId) -> Option<String> {
        let state = self.state_ref(id)?;
        let entry = self.entry(state.block)?;
        let mut key = entry.name.clone();
        for (slot, property) in entry.properties.iter().enumerate() {
            let value = entry.value(state.index, PropertyId(u8::try_from(slot).ok()?))?;
            let name = property.values.get(usize::from(value))?;
            key.push(if slot == 0 { '[' } else { ',' });
            key.push_str(&property.name);
            key.push('=');
            key.push_str(name);
        }
        if !entry.properties.is_empty() {
            key.push(']');
        }
        Some(key)
    }

    /// The canonical key of the state `name` names here: a row's key (its state, whatever key
    /// it stores), else a type's name (its default state). `None` when it names neither (comparing
    /// a world's stored settings with a renamed pack's).
    pub fn resolve_name(&self, name: &str) -> Option<String> {
        if let Some(id) = self.id_of(name) {
            return self.state_key(id).or_else(|| Some(name.to_owned()));
        }
        self.type_of(name)
            .and_then(|block| self.default_state(block))
            .and_then(|id| self.state_key(id))
    }

    /// The state index of `id` within its type (`None` as for [`BlockRegistry::block_type`]).
    pub fn state_index(&self, id: BlockId) -> Option<u16> {
        self.state_ref(id).map(|state| state.index)
    }

    /// The value number of `property` in state `id`.
    pub fn value(&self, id: BlockId, property: PropertyId) -> Option<u16> {
        let state = self.state_ref(id)?;
        self.entry(state.block)?.value(state.index, property)
    }

    /// The value name of `property` in state `id`.
    pub fn value_name(&self, id: BlockId, property: PropertyId) -> Option<&str> {
        let state = self.state_ref(id)?;
        let entry = self.entry(state.block)?;
        let value = entry.value(state.index, property)?;
        entry
            .properties
            .get(usize::from(property.0))?
            .values
            .get(usize::from(value))
            .map(String::as_str)
    }

    /// The canonical id of state `id` with `property` set to value number `value`: two array
    /// loads, no string comparison.
    pub fn with_property(&self, id: BlockId, property: PropertyId, value: u16) -> Option<BlockId> {
        let state = self.state_ref(id)?;
        let entry = self.entry(state.block)?;
        let index = entry.with_value(state.index, property, value)?;
        entry.states.get(usize::from(index)).copied()
    }

    /// The canonical id of type `block`'s default state.
    pub fn default_state(&self, block: BlockType) -> Option<BlockId> {
        let entry = self.entry(block)?;
        entry.states.get(usize::from(entry.default)).copied()
    }

    /// The canonical id of `id`'s state (itself unless it is an alias; a placeholder or an
    /// untyped id is its own). Compare states with this or [`BlockRegistry::block_type`],
    /// never raw ids: an alias and its canonical id are different numbers in chunks.
    pub fn canonical(&self, id: BlockId) -> BlockId {
        self.state_ref(id)
            .and_then(|state| {
                self.entry(state.block)?
                    .states
                    .get(usize::from(state.index))
                    .copied()
            })
            .unwrap_or(id)
    }

    /// The shape tables (the snapshot and the content hash write them).
    pub fn shape_tables(&self) -> &ShapeTables {
        &self.shape_tables
    }

    /// `id`'s index in [`ShapeTables::sets`] (the snapshot writes, per typed state, its
    /// canonical id's).
    pub fn shape_set_index(&self, id: BlockId) -> Option<u16> {
        self.shape_set_of.get(usize::from(id.0)).copied()
    }

    /// The number of block types (0 in an untyped registry).
    pub fn type_count(&self) -> usize {
        self.types.len()
    }

    /// The block types as declared, in type order (empty for an untyped registry): what a
    /// world's registry is built with besides its rows (`game_content::blocks::assign_block_ids`).
    pub fn type_defs(&self) -> Vec<BlockTypeDef> {
        self.types.iter().map(TypeEntry::def).collect()
    }

    /// The block tags shared code reads (ADR 0040), sorted by name: what a registry built from
    /// this one ([`with_types_and_tags`](Self::with_types_and_tags)) must be given again.
    pub fn tag_defs(&self) -> &[BlockTagDef] {
        &self.tags
    }

    /// Never true: `mossholm:air` is always registered.
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// Whether `id` is registered (ids are dense: `BlockId(0)` to `BlockId(len - 1)`).
    pub fn contains(&self, id: BlockId) -> bool {
        usize::from(id.0) < self.len()
    }

    /// Every registered id, in order, from [`BlockId::AIR`]. Borrows nothing.
    pub fn ids(&self) -> impl Iterator<Item = BlockId> + use<> {
        // `new` caps the length at 65536, so every index fits in u16.
        (0..self.len()).map_while(|index| u16::try_from(index).ok().map(BlockId))
    }

    /// Every block in id order: `(id, name, flags, map colour)`.
    pub fn iter(&self) -> impl Iterator<Item = (BlockId, &str, BlockFlags, [u8; 3])> {
        self.ids()
            .zip(&self.names)
            .zip(self.flags.iter().zip(&self.colors))
            .map(|((id, name), (&flags, &color))| (id, name.as_str(), flags, color))
    }

    /// Flags of `id`; an id past the end behaves as [`BlockFlags::UNKNOWN_BLOCK`].
    pub fn flags(&self, id: BlockId) -> BlockFlags {
        self.flags
            .get(usize::from(id.0))
            .copied()
            .unwrap_or(BlockFlags::UNKNOWN_BLOCK)
    }

    pub fn is(&self, id: BlockId, flag: BlockFlags) -> bool {
        self.flags(id).contains(flag)
    }

    pub fn name(&self, id: BlockId) -> Option<&str> {
        self.names.get(usize::from(id.0)).map(String::as_str)
    }

    pub fn color(&self, id: BlockId) -> Option<[u8; 3]> {
        self.colors.get(usize::from(id.0)).copied()
    }

    /// The id of the state key `name` (exact, canonical text), in O(log n).
    pub fn id_of(&self, name: &str) -> Option<BlockId> {
        self.index.get(name).copied()
    }
}

/// `namespace:path`, both parts valid for [`is_valid_name_part`].
pub fn is_valid_name(name: &str) -> bool {
    name.split_once(':')
        .is_some_and(|(ns, path)| is_valid_name_part(ns) && is_valid_name_part(path))
}

/// One part of a block name (namespace or path): non-empty, only `[a-z0-9_]`. A pack id is a
/// namespace, so it follows this rule too.
pub fn is_valid_name_part(part: &str) -> bool {
    !part.is_empty()
        && part
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

#[cfg(test)]
mod tests;
