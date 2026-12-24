//! Block registry: what each `BlockId` *is*, loaded from content packs instead of hard-coded
//! (report "Modular content and voxel mods", ADR 0009).
//!
//! A block state has three identities: its state key (`ns:block`, or `ns:block[axis=y]` once
//! blocks have properties: ADR 0033, [`StateKey`]; stable on disk and in content files),
//! its `BlockId` (index in this registry), and its flags (looked up by id in flat tables,
//! cheap enough for the mesher and the simulation's inner loops).

use std::collections::BTreeMap;

use crate::Cell;
use crate::chunk::storage::BlockId;
use crate::fluid::{FluidMotion, FluidState};
use crate::interact::Interact;
use crate::light::{Dampening, Emission, MAX_LIGHT_LEVEL};
use crate::motion::Motion;
use crate::shape::{
    ALL_FACES, CONNECTION_FACES, CONNECTION_VARIANTS, Corner, FaceSupport, Need, Shape,
    ShapeVariant, StateShapes, face_axis,
};
use crate::spatial::raycast::Face;
use crate::surface::{Climb, Surface};

mod multi_cell;
mod shapes;
mod state;
mod state_key;

pub use multi_cell::{MAX_PART_DISTANCE, MAX_PARTS, MultiCell, PART};
pub use shapes::{
    EMPTY_SHAPE, FULL_SHAPE, SUPPORT_FULL, SUPPORT_NONE, ShapeSet, ShapeTables, TooManyShapes,
};
pub use state::{
    BlockTagDef, BlockType, BlockTypeDef, Branching, Loss, MAX_JOINS, MAX_STATES_PER_BLOCK,
    PropertyDef, PropertyId, Remains, RowState, TypeError, ValueAlias,
};
use state::{StateRef, TypeEntry};
pub use state_key::{MAX_PROPERTIES, StateKey, StateKeyError};

/// Name of the block that must be registered first, as `BlockId(0)`.
pub const AIR_NAME: &str = "mossholm:air";

/// Names the air row (id 0) of a world created before the base pack was renamed from `core`
/// to `mossholm` (step B1-4b) keeps: rows are never rewritten, so such a world still has it at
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
    /// component (ADR 0033, step B1-6b).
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
/// rows in id order (`game_content::assign_block_ids`), and `game_persistence` stores them.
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
    /// Key → id, for [`BlockRegistry::id_of`] (step B1-1: a linear scan before).
    index: BTreeMap<String, BlockId>,
    /// Block types (step B1-2), empty in an untyped registry ([`BlockRegistry::new`]).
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
    /// Every state's shapes, deduplicated (ADR 0034, step B3-1a).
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
}

impl BlockRegistry {
    /// Assigns `BlockId(i)` to `defs[i]`. The caller decides the order (the content loader
    /// makes it deterministic, and later the world's persisted name table fixes it). Names
    /// are checked for length first, so no error ever carries a long name.
    pub fn new(defs: Vec<BlockDef>) -> Result<Self, RegistryError> {
        if let Some(def) = defs.iter().find(|def| def.name.len() > MAX_BLOCK_NAME_LEN) {
            return Err(RegistryError::NameTooLong {
                start: def.name.chars().take(32).collect(),
                len: def.name.len(),
            });
        }
        match defs.first() {
            None => return Err(RegistryError::Empty),
            Some(first) if !is_air_name(&first.name) => {
                return Err(RegistryError::FirstNotAir(first.name.clone()));
            }
            Some(_) => {}
        }
        if defs.len() > usize::from(u16::MAX) + 1 {
            return Err(RegistryError::TooMany(defs.len()));
        }
        let mut seen = std::collections::BTreeSet::new();
        for def in &defs {
            // A state key (ADR 0033): a bare name or one with sorted properties.
            match StateKey::parse(&def.name) {
                Err(_) => return Err(RegistryError::InvalidName(def.name.clone())),
                Ok(key) if !key.is_canonical() => {
                    return Err(RegistryError::NotCanonical(def.name.clone()));
                }
                Ok(_) => {}
            }
            let unknown = def.flags.0 & !BlockFlags::KNOWN.0;
            if unknown != 0 {
                return Err(RegistryError::UnknownFlags {
                    name: def.name.clone(),
                    bits: unknown,
                });
            }
            if def.flags.contains(BlockFlags::LIQUID)
                && (def.flags.contains(BlockFlags::SOLID) || def.flags.contains(BlockFlags::OPAQUE))
            {
                return Err(RegistryError::FluidFlags(def.name.clone()));
            }
            if !seen.insert(def.name.as_str()) {
                return Err(RegistryError::Duplicate(def.name.clone()));
            }
        }
        let mut registry = Self {
            names: Vec::with_capacity(defs.len()),
            flags: Vec::with_capacity(defs.len()),
            colors: Vec::with_capacity(defs.len()),
            index: BTreeMap::new(),
            types: Vec::new(),
            type_index: BTreeMap::new(),
            state_of: vec![None; defs.len()],
            fluid_of: Vec::new(),
            front_of: Vec::new(),
            shape_tables: ShapeTables::default(),
            shape_set_of: Vec::new(),
            tags: Vec::new(),
            tag_members: Vec::new(),
            motion_reach: None,
        };
        // `defs.len()` is at most 65536 (checked above), so every index fits in u16.
        for (id, def) in (0..=u16::MAX).map(BlockId).zip(defs) {
            registry.index.insert(def.name.clone(), id);
            registry.names.push(def.name);
            registry.flags.push(def.flags);
            registry.colors.push(def.color);
        }
        registry.build_shapes()?;
        Ok(registry)
    }

    /// Fills the shape tables (`registry/shapes.rs` for the order): type by type, its declared
    /// sets then its corner variants' shapes (step B3-6a), then each id's set (its state's, or
    /// its flags'). Run again when the types are attached.
    fn build_shapes(&mut self) -> Result<(), RegistryError> {
        let mut tables = ShapeTables::default();
        for entry in &mut self.types {
            entry.state_sets = entry
                .shapes
                .iter()
                .map(|shapes| tables.intern(shapes))
                .collect::<Result<_, _>>()?;
            // Step B3-6a: each state's corner variants, right after its type's sets.
            let mut corner_shapes = Vec::with_capacity(entry.corners.len());
            for corners in &entry.corners {
                let mut state = [[0; 2]; 4];
                for (slot, corner) in state.iter_mut().zip(corners) {
                    *slot = [
                        tables.intern_shape(&corner.collision)?,
                        tables.intern_shape(&corner.selection)?,
                    ];
                }
                corner_shapes.push(state);
            }
            entry.corner_shapes = corner_shapes;
            // ADR 0034 amendment of 2026-12-19: each state's connected variants, after them.
            let mut connection_shapes = Vec::with_capacity(entry.connections.len());
            for variants in &entry.connections {
                let mut state = [[0; 2]; CONNECTION_VARIANTS];
                for (slot, variant) in state.iter_mut().zip(variants) {
                    *slot = [
                        tables.intern_shape(&variant.collision)?,
                        tables.intern_shape(&variant.selection)?,
                    ];
                }
                connection_shapes.push(state);
            }
            entry.connection_shapes = connection_shapes;
        }
        let mut sets = Vec::with_capacity(self.names.len());
        for (index, flags) in self.flags.iter().enumerate() {
            let declared = self
                .state_of
                .get(index)
                .copied()
                .flatten()
                .and_then(|state| {
                    self.types
                        .get(usize::from(state.block.0))?
                        .state_sets
                        .get(usize::from(state.index))
                        .copied()
                });
            let set = match declared {
                Some(set) => set,
                None => tables.intern(&StateShapes::of_flags(
                    flags.contains(BlockFlags::SOLID),
                    flags.contains(BlockFlags::OPAQUE),
                    index == 0,
                ))?,
            };
            sets.push(set);
        }
        self.shape_tables = tables;
        self.shape_set_of = sets;
        Ok(())
    }

    /// A typed registry (step B1-2, ADR 0033): `defs` as [`BlockRegistry::new`], and `types`
    /// the block types the content declares. Every key must name one state of its type (its
    /// properties exactly the type's, each with one of its values), except a placeholder
    /// (`UNKNOWN`, a block no pack defines any more); every state of every type must have an
    /// id, the smallest being its canonical one.
    pub fn with_types(
        defs: Vec<BlockDef>,
        types: Vec<BlockTypeDef>,
    ) -> Result<Self, RegistryError> {
        Self::with_types_and_tags(defs, types, Vec::new())
    }

    /// [`with_types`](Self::with_types) with the block tags its types' `support_on` may name
    /// (`#ns:tag`, ADR 0040), sorted by name, each with its member types sorted.
    pub fn with_types_and_tags(
        defs: Vec<BlockDef>,
        types: Vec<BlockTypeDef>,
        tags: Vec<BlockTagDef>,
    ) -> Result<Self, RegistryError> {
        let mut registry = Self::typed(defs, types, tags)?;
        let mut rows = Vec::with_capacity(registry.len());
        for (name, flags) in registry.names.iter().zip(&registry.flags) {
            // A placeholder belongs to no type, even when its block has one now (an older key
            // of it, such as a bare name before the block gained properties).
            if flags.contains(BlockFlags::UNKNOWN) {
                rows.push(None);
                continue;
            }
            // Every name passed `new`'s key check.
            let key =
                StateKey::parse(name).map_err(|_| RegistryError::InvalidName(name.clone()))?;
            let state = registry
                .type_index
                .get(key.block())
                .and_then(|&block| {
                    let index = registry
                        .types
                        .get(usize::from(block.0))?
                        .index_of(key.properties())?;
                    Some(RowState { block, index })
                })
                .ok_or_else(|| RegistryError::NoSuchState(name.clone()))?;
            rows.push(Some(state));
        }
        registry.assign_states(rows)?;
        registry.build_shapes()?;
        Ok(registry)
    }

    /// A typed registry whose rows' states are given (step B1-4, ADR 0033: a world's rows
    /// resolved by the current content, `game_content::assign_block_ids`): `rows[i]` is the
    /// state id `i` names (`None` for a placeholder, and only for one). Several rows may name
    /// one state: the smallest id is its canonical one, the others are aliases. Every state of
    /// every type must be named.
    pub fn with_states(
        defs: Vec<BlockDef>,
        types: Vec<BlockTypeDef>,
        rows: Vec<Option<RowState>>,
    ) -> Result<Self, RegistryError> {
        Self::with_states_and_tags(defs, types, Vec::new(), rows)
    }

    /// [`with_states`](Self::with_states) with the content's block tags (ADR 0040): a world's
    /// registry gets the tags of the content it resolves (`BlockRegistry::tag_defs`), or its
    /// types' `#` supports would not resolve.
    pub fn with_states_and_tags(
        defs: Vec<BlockDef>,
        types: Vec<BlockTypeDef>,
        tags: Vec<BlockTagDef>,
        rows: Vec<Option<RowState>>,
    ) -> Result<Self, RegistryError> {
        let mut registry = Self::typed(defs, types, tags)?;
        if rows.len() != registry.len() {
            return Err(RegistryError::RowCount {
                rows: rows.len(),
                ids: registry.len(),
            });
        }
        for ((name, flags), row) in registry.names.iter().zip(&registry.flags).zip(&rows) {
            let placeholder = flags.contains(BlockFlags::UNKNOWN);
            let valid = match row {
                None => placeholder,
                Some(state) => {
                    !placeholder
                        && registry
                            .types
                            .get(usize::from(state.block.0))
                            .is_some_and(|entry| usize::from(state.index) < entry.state_count())
                }
            };
            if !valid {
                return Err(RegistryError::NoSuchState(name.clone()));
            }
        }
        registry.assign_states(rows)?;
        registry.build_shapes()?;
        Ok(registry)
    }

    /// `defs` as [`BlockRegistry::new`], with `types` attached and no state assigned yet.
    fn typed(
        defs: Vec<BlockDef>,
        types: Vec<BlockTypeDef>,
        tags: Vec<BlockTagDef>,
    ) -> Result<Self, RegistryError> {
        if types.len() > usize::from(u16::MAX) + 1 {
            return Err(TypeError::TooManyTypes.into());
        }
        let mut registry = Self::new(defs)?;
        for (number, def) in (0..=u16::MAX).map(BlockType).zip(types) {
            let entry = TypeEntry::new(def)?;
            if registry
                .type_index
                .insert(entry.name.clone(), number)
                .is_some()
            {
                return Err(TypeError::Duplicate(entry.name).into());
            }
            // ADR 0051: known once, so a content that moves no body costs the simulation nothing.
            if !entry.motion.is_empty() {
                let reach = registry.motion_reach.get_or_insert([0; 6]);
                for lift in entry.motion.iter().filter_map(|motion| motion.lift) {
                    for (face, far) in crate::Face::ALL.iter().zip(reach.iter_mut()) {
                        if *face == lift.toward {
                            *far = lift.reach.max(*far);
                        }
                    }
                }
            }
            registry.types.push(entry);
        }
        // ADR 0040: the tags, checked once every type is known (sorted by name, valid names,
        // members sorted, each once, each a type).
        let mut tag_members: Vec<Vec<BlockType>> = Vec::with_capacity(tags.len());
        for (index, tag) in tags.iter().enumerate() {
            let valid = is_valid_name(&tag.name)
                && tags.get(index + 1).is_none_or(|next| tag.name < next.name)
                && tag.members.windows(2).all(|pair| pair[0] < pair[1]);
            let types: Option<Vec<BlockType>> = tag
                .members
                .iter()
                .map(|name| registry.type_index.get(name).copied())
                .collect();
            match types {
                Some(mut types) if valid => {
                    // Sorted by type number for the binary search (names sort otherwise).
                    types.sort_unstable();
                    tag_members.push(types);
                }
                _ => return Err(TypeError::InvalidTag(tag.name.clone()).into()),
            }
        }
        // Step B3-5a: the types each one stands on, by name, and the tags it names by index
        // (never expanded), once every type is known.
        let mut named = vec![false; tags.len()];
        for entry in &mut registry.types {
            let mut resolved = Vec::with_capacity(entry.support_on.len());
            let mut resolved_tags = Vec::new();
            for name in &entry.support_on {
                if let Some(tag) = name.strip_prefix('#') {
                    let index = tags
                        .binary_search_by(|def| def.name.as_str().cmp(tag))
                        .ok()
                        .and_then(|index| u16::try_from(index).ok())
                        .ok_or_else(|| TypeError::UnknownSupportTag {
                            block: entry.name.clone(),
                            tag: tag.to_owned(),
                        })?;
                    if let Some(flag) = named.get_mut(usize::from(index)) {
                        *flag = true;
                    }
                    resolved_tags.push(index);
                    continue;
                }
                let block = registry.type_index.get(name).copied().ok_or_else(|| {
                    TypeError::UnknownSupportBlock {
                        block: entry.name.clone(),
                        name: name.clone(),
                    }
                })?;
                resolved.push(block);
            }
            resolved.sort_unstable();
            resolved_tags.sort_unstable();
            entry.support_types = resolved;
            entry.support_tags = resolved_tags;
        }
        // Only the tags some `on` names (one form per table: a dead tag would change the hash
        // and cost a snapshot room for nothing).
        if let Some(index) = named.iter().position(|named| !named) {
            let name = tags
                .get(index)
                .map(|tag| tag.name.clone())
                .unwrap_or_default();
            return Err(TypeError::InvalidTag(name).into());
        }
        registry.tag_members = tag_members;
        registry.tags = tags;
        // What a type leaves in its place (ADR 0033 amendment of 2026-12-23): other blocks of the
        // registry, no fluid (it lies in a layer of its own).
        let stays = |entry: &TypeEntry, name: &String| {
            registry
                .type_of(name)
                .and_then(|block| registry.entry(block))
                .is_some_and(|other| other.name != entry.name && other.fluid.is_none())
        };
        for entry in &registry.types {
            let Some(remains) = &entry.remains else {
                continue;
            };
            let mut left = remains.left.iter().flatten().peekable();
            let fits = entry.fluid.is_none() && left.peek().is_some();
            if !fits || !left.all(|name| stays(entry, name)) {
                return Err(TypeError::BadRemains(entry.name.clone()).into());
            }
        }
        Ok(registry)
    }

    /// Records each row's state and each state's canonical id (the smallest id naming it: ids
    /// are visited in order); refuses a state no row names.
    fn assign_states(&mut self, rows: Vec<Option<RowState>>) -> Result<(), RegistryError> {
        for entry in &mut self.types {
            entry.states = vec![BlockId::AIR; entry.state_count()];
        }
        let mut named: Vec<Vec<bool>> = self
            .types
            .iter()
            .map(|entry| vec![false; entry.state_count()])
            .collect();
        for ((id, row), slot) in self.ids().zip(rows).zip(&mut self.state_of) {
            let Some(RowState { block, index }) = row else {
                continue;
            };
            *slot = Some(StateRef { block, index });
            let at = (usize::from(block.0), usize::from(index));
            if let (Some(entry), Some(seen)) = (
                self.types.get_mut(at.0),
                named.get_mut(at.0).and_then(|seen| seen.get_mut(at.1)),
            ) && !*seen
            {
                *seen = true;
                if let Some(canonical) = entry.states.get_mut(at.1) {
                    *canonical = id;
                }
            }
        }
        for (entry, seen) in self.types.iter().zip(&named) {
            if let Some(index) = seen.iter().position(|named| !named) {
                return Err(RegistryError::MissingState {
                    block: entry.name.clone(),
                    index: u16::try_from(index).unwrap_or(u16::MAX),
                });
            }
        }
        // ADR 0047: exactly the states of fluid types are `LIQUID`.
        for id in self.ids() {
            let of_a_fluid = self
                .state_ref(id)
                .and_then(|state| self.entry(state.block))
                .is_some_and(|entry| entry.fluid.is_some());
            if self.is(id, BlockFlags::LIQUID) != of_a_fluid {
                return Err(RegistryError::FluidFlags(
                    self.name(id).unwrap_or_default().to_owned(),
                ));
            }
        }
        if self.types.iter().any(|entry| entry.fluid.is_some()) {
            self.fluid_of = self.ids().map(|id| self.read_fluid(id)).collect();
        }
        self.front_of = self.ids().map(|id| self.read_front_face(id)).collect();
        Ok(())
    }

    /// [`Self::fluid`], by the names of its properties.
    fn read_fluid(&self, id: BlockId) -> Option<FluidState> {
        let block = self.block_type(id)?;
        self.type_fluid(block)?;
        let read = |name: &str| self.value(id, self.property_id(block, name)?);
        let level = u8::try_from(read(crate::FLUID_LEVEL)?).ok()?;
        let falling = read(crate::FLUID_FALLING)? == 1;
        Some(FluidState { level, falling })
    }

    /// [`Self::front_face`], by the name of its `facing`.
    fn read_front_face(&self, id: BlockId) -> Option<Face> {
        let facing = self.property_id(self.block_type(id)?, "facing")?;
        match self.value_name(id, facing)? {
            "north" => Some(Face::NegZ),
            "east" => Some(Face::PosX),
            "south" => Some(Face::PosZ),
            "west" => Some(Face::NegX),
            _ => None,
        }
    }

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
    /// stores (an alias, or a bare name resolved to a default: step B1-4); `None` as for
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
    /// it stores), else a type's name (its default state). `None` when it names neither (step
    /// B1-4b: comparing a world's stored settings with a renamed pack's).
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

    /// What `id`'s state needs to stand (step B3-5a: the `requires_support` component, a side
    /// and an area turned with the state); `None` for most blocks, an untyped or unknown id, and
    /// a part of a block of several cells whose support is another part of it (ADR 0056:
    /// [`BlockRegistry::held_by`] asks for that part).
    #[must_use]
    pub fn required_support(&self, id: BlockId) -> Option<Need> {
        self.shape_tables
            .need(self.shape_set(id)?)
            .filter(|need| self.part_across(id, need.face).is_none())
    }

    /// Whether `id`'s state stands next to `neighbour`, the block across its needed face (step
    /// B3-5a): the support `neighbour` offers on the face touching it covers the needed area.
    /// True when it needs nothing. One rule for placing and for breaking.
    #[must_use]
    pub fn stands_on(&self, id: BlockId, neighbour: BlockId) -> bool {
        self.required_support(id).is_none_or(|need| {
            self.support_offered(neighbour, need.face.opposite())
                .covers(need.area)
                && self.may_stand_on(id, neighbour)
        })
    }

    /// Whether `neighbour`'s block is one `id`'s block may stand on: any block when its
    /// `requires_support` names none, else one of the types it names (`on`, step B3-5a),
    /// directly or through a block tag (ADR 0040; an empty tag names none). A placeholder or an
    /// unknown id counts as one: a block of a removed pack still holds what stands on it (the
    /// audit's D05), as it offers a full face.
    pub(crate) fn may_stand_on(&self, id: BlockId, neighbour: BlockId) -> bool {
        let Some(entry) = self
            .block_type(id)
            .and_then(|block| self.types.get(usize::from(block.0)))
        else {
            return true;
        };
        // The list as declared, not as resolved: a list naming only a tag no block joins
        // (ADR 0040) resolves to nothing and lets the block stand on nothing, never on anything.
        entry.support_on.is_empty()
            || self.block_type(neighbour).is_none_or(|other| {
                entry.support_types.binary_search(&other).is_ok()
                    || entry.support_tags.iter().any(|&tag| {
                        self.tag_members
                            .get(usize::from(tag))
                            .is_some_and(|members| members.binary_search(&other).is_ok())
                    })
            })
    }

    /// The block type names `id`'s block may stand on (empty: any), as its type declares them.
    #[must_use]
    pub fn support_on(&self, id: BlockId) -> &[String] {
        self.block_type(id)
            .and_then(|block| self.types.get(usize::from(block.0)))
            .map_or(&[], |entry| entry.support_on.as_slice())
    }

    /// `id`'s connection group, if its block has one.
    #[must_use]
    pub fn connects_group(&self, id: BlockId) -> Option<&str> {
        self.block_type(id)
            .and_then(|block| self.types.get(usize::from(block.0)))
            .and_then(|entry| entry.connects.as_deref())
    }

    /// Whether `a` connects to `b`: both in one connection group (connected blocks, step B1-10).
    #[must_use]
    pub fn connects(&self, a: BlockId, b: BlockId) -> bool {
        self.connects_group(a)
            .is_some_and(|group| self.connects_group(b) == Some(group))
    }

    /// `id`'s shape set (ADR 0034); `None` for an id past the end.
    fn shape_set(&self, id: BlockId) -> Option<ShapeSet> {
        let set = *self.shape_set_of.get(usize::from(id.0))?;
        self.shape_tables.sets().get(usize::from(set)).copied()
    }

    /// What stops a body in `id`'s cell; the full cube for an unknown id (as
    /// [`BlockFlags::UNKNOWN_BLOCK`]).
    pub fn collision(&self, id: BlockId) -> &Shape {
        let index = self.shape_set(id).map_or(FULL_SHAPE, |set| set.collision);
        self.shape_tables.shape(index)
    }

    /// Whether `id`'s block forms corners with its neighbours (step B3-6a, the `corners`
    /// component).
    #[must_use]
    pub fn forms_corners(&self, id: BlockId) -> bool {
        self.corner_entry(id).is_some()
    }

    fn corner_entry(&self, id: BlockId) -> Option<(&TypeEntry, u16)> {
        let state = self.state_ref(id)?;
        let entry = self.entry(state.block)?;
        (!entry.corner_shapes.is_empty()).then_some((entry, state.index))
    }

    /// The shape indexes of `id`'s `corner` variant: (collision, selection).
    fn corner_indexes(&self, id: BlockId, corner: Corner) -> Option<[u16; 2]> {
        let (entry, index) = self.corner_entry(id)?;
        let slot = Corner::ALL.iter().position(|one| *one == corner)?;
        entry
            .corner_shapes
            .get(usize::from(index))
            .and_then(|state| state.get(slot))
            .copied()
    }

    /// The shape indexes of `id`'s connected variant for `mask`: (collision, selection).
    fn connection_indexes(&self, id: BlockId, mask: u8) -> Option<[u16; 2]> {
        let state = self.state_ref(id)?;
        self.entry(state.block)?
            .connection_shapes
            .get(usize::from(state.index))
            .and_then(|variants| variants.get(usize::from(mask)))
            .copied()
    }

    fn variant_indexes(&self, id: BlockId, variant: ShapeVariant) -> Option<[u16; 2]> {
        match variant {
            ShapeVariant::Corner(corner) => self.corner_indexes(id, corner),
            ShapeVariant::Connected(mask) => self.connection_indexes(id, mask),
            // Computed on read, never tabulated (`collision_at`, `selection_at`).
            ShapeVariant::Branch { .. } => None,
        }
    }

    /// What `id` collides with in `variant` (its own collision without one, or for a block
    /// whose shape no neighbour chooses).
    pub fn collision_at(
        &self,
        id: BlockId,
        variant: Option<ShapeVariant>,
    ) -> std::borrow::Cow<'_, Shape> {
        if let Some(ShapeVariant::Branch { arms }) = variant
            && let Some((radius, solid_from)) = self.branch(id)
        {
            return std::borrow::Cow::Owned(
                Shape::collision(crate::shape::branch_boxes(radius, arms, solid_from))
                    .unwrap_or_default(),
            );
        }
        std::borrow::Cow::Borrowed(
            match variant.and_then(|variant| self.variant_indexes(id, variant)) {
                Some([collision, _]) => self.shape_tables.shape(collision),
                None => self.collision(id),
            },
        )
    }

    /// What the aiming ray hits in `id`'s cell, and what is drawn, in `variant`.
    pub fn selection_at(
        &self,
        id: BlockId,
        variant: Option<ShapeVariant>,
    ) -> std::borrow::Cow<'_, Shape> {
        if let Some(ShapeVariant::Branch { arms }) = variant
            && let Some((radius, _)) = self.branch(id)
        {
            return match Shape::selection(crate::shape::branch_boxes(radius, arms, 1)) {
                Ok(shape) => std::borrow::Cow::Owned(shape),
                Err(_) => std::borrow::Cow::Borrowed(self.selection(id)),
            };
        }
        std::borrow::Cow::Borrowed(
            match variant.and_then(|variant| self.variant_indexes(id, variant)) {
                Some([_, selection]) => self.shape_tables.shape(selection),
                None => self.selection(id),
            },
        )
    }

    /// The radius and `solid_from` of branching state `id` (ADR 0034 amendment of
    /// 2026-12-21), `None` for any other id.
    #[must_use]
    pub fn branch(&self, id: BlockId) -> Option<(u8, u8)> {
        let state = self.state_ref(id)?;
        let branching = self.entry(state.block)?.branching.as_ref()?;
        Some((
            *branching.radii.get(usize::from(state.index))?,
            branching.solid_from,
        ))
    }

    /// The arms branching state `id` grows toward its neighbours (`neighbour(face)`: the cell
    /// across `face`, `None` when unknown), in `Face as usize` order (ADR 0034 amendment of
    /// 2026-12-21, option M): toward a single cell of the same type, the thinner of the two
    /// radii; below, toward a cell offering a full top face, its own radius (a stem stands on
    /// the ground); otherwise, or toward an unknown cell, none. All zero for any other id.
    pub fn branch_arms(&self, id: BlockId, neighbour: impl Fn(Face) -> Option<Cell>) -> [u8; 6] {
        let mut arms = [0; 6];
        let Some((radius, _)) = self.branch(id) else {
            return arms;
        };
        let own = self.block_type(id);
        for face in Face::ALL {
            let Some(cell) = neighbour(face) else {
                continue;
            };
            let same_type = !cell.is_mixed() && own.is_some() && self.block_type(cell.first) == own;
            let arm = if same_type {
                self.branch(cell.first)
                    .map_or(0, |(theirs, _)| radius.min(theirs))
            } else if face == Face::NegY
                && self.cell_support_offered(cell, Face::PosY) == FaceSupport::Full
            {
                radius
            } else {
                0
            };
            if let Some(slot) = arms.get_mut(face as usize) {
                *slot = arm;
            }
        }
        arms
    }

    /// Whether `id`'s shape is chosen by its neighbours when read (a block forming corners, a
    /// connected block, a branching block): the one test every reader makes before
    /// [`Self::variant_at`].
    #[must_use]
    pub fn derives_from_neighbours(&self, id: BlockId) -> bool {
        self.forms_corners(id) || self.connects_shapes(id) || self.branch(id).is_some()
    }

    /// Whether `id`'s block is a connected block (the `connected` component).
    #[must_use]
    pub fn connects_shapes(&self, id: BlockId) -> bool {
        self.state_ref(id)
            .and_then(|state| self.entry(state.block))
            .is_some_and(|entry| !entry.connections.is_empty())
    }

    /// The variant `id` takes from its neighbours (`neighbour(face)`: the cell across `face`,
    /// `None` when unknown): its corner, or its connection mask; `None` for a block whose
    /// shape no neighbour chooses, or a block forming corners its neighbours leave straight.
    pub fn variant_at(
        &self,
        id: BlockId,
        neighbour: impl Fn(Face) -> Option<Cell>,
    ) -> Option<ShapeVariant> {
        if self.forms_corners(id) {
            return self
                .corner_at(id, |face| neighbour(face).map(|cell| cell.first))
                .map(ShapeVariant::Corner);
        }
        if self.branch(id).is_some() {
            return Some(ShapeVariant::Branch {
                arms: self.branch_arms(id, neighbour),
            });
        }
        self.connects_shapes(id)
            .then(|| ShapeVariant::Connected(self.connection_mask(id, neighbour)))
    }

    /// The sides `id` connects to (ADR 0034 amendment of 2026-12-19), bit `i` for
    /// [`CONNECTION_FACES`]`[i]`: a side connects when the cell across it is known and either
    /// holds a connected block of `id`'s `connects` group, or, when `id`'s type accepts full
    /// faces, offers a full face on the touching side (the whole cell: a mixed cell's halves
    /// together). A connected block's own sides offer only its post, so two groups never
    /// join; an unknown cell never connects.
    pub fn connection_mask(&self, id: BlockId, neighbour: impl Fn(Face) -> Option<Cell>) -> u8 {
        let Some(group) = self.connects_group(id) else {
            return 0;
        };
        let full_faces = self
            .state_ref(id)
            .and_then(|state| self.entry(state.block))
            .is_some_and(|entry| entry.connects_full_faces);
        // A tapered stack (`connects_vertically`): bit 0 below, bit 1 above.
        let vertical = self
            .state_ref(id)
            .and_then(|state| self.entry(state.block))
            .is_some_and(|entry| entry.connects_vertically);
        let faces: &[Face] = if vertical {
            &[Face::NegY, Face::PosY]
        } else {
            &CONNECTION_FACES
        };
        let mut mask = 0;
        for (bit, &face) in faces.iter().enumerate() {
            let Some(cell) = neighbour(face) else {
                continue;
            };
            let joins = !cell.is_mixed()
                && ((self.connects_shapes(cell.first)
                    && self.connects_group(cell.first) == Some(group))
                    || self.offers_side(cell.first, face.opposite(), group));
            let full =
                full_faces && self.cell_support_offered(cell, face.opposite()) == FaceSupport::Full;
            if joins || full {
                mask |= 1 << bit;
            }
        }
        mask
    }

    /// The corner `id` forms with its neighbours (step B3-6a; `neighbour(face)` is the block
    /// across `face` of its cell, `None` when unknown), or none (straight). Only blocks
    /// forming corners take part, by their `facing` (four values) and `half` (a type without
    /// `half` makes corners only with types without one), never by name. Behind it, a perpendicular one of the same half makes
    /// an outer corner on the side that one's back points to, unless the cell across from
    /// that side continues its straight run (one facing and half like it); otherwise, in
    /// front of it, a perpendicular one of the same half makes an inner corner on the side
    /// its back points to, unless the cell on that side continues the run. Unknown cells
    /// count as no such block: the corner is that of the cells both sides know.
    pub fn corner_at(
        &self,
        id: BlockId,
        neighbour: impl Fn(Face) -> Option<BlockId>,
    ) -> Option<Corner> {
        let (front, half) = self.corner_pose(id)?;
        let pose = |face: Face| neighbour(face).and_then(|other| self.corner_pose(other));
        let continues = |face: Face| pose(face) == Some((front, half));
        let perpendicular = |other: Face| face_axis(other).0 != face_axis(front).0;
        let left = left_of(front);
        if let Some((other, other_half)) = pose(front.opposite())
            && other_half == half
            && perpendicular(other)
        {
            let side = other.opposite();
            if !continues(side.opposite()) {
                return Some(if side == left {
                    Corner::OuterLeft
                } else {
                    Corner::OuterRight
                });
            }
        }
        if let Some((other, other_half)) = pose(front)
            && other_half == half
            && perpendicular(other)
        {
            let side = other.opposite();
            if !continues(side) {
                return Some(if side == left {
                    Corner::InnerLeft
                } else {
                    Corner::InnerRight
                });
            }
        }
        None
    }

    /// The front face and the `half` value index of a block forming corners.
    fn corner_pose(&self, id: BlockId) -> Option<(Face, Option<u16>)> {
        let half = self.corner_entry(id)?.0.half;
        Some((
            self.front_face(id)?,
            half.and_then(|half| self.value(id, half)),
        ))
    }

    /// What the aiming ray hits in `id`'s cell; the full cube for an unknown id.
    pub fn selection(&self, id: BlockId) -> &Shape {
        let index = self.shape_set(id).map_or(FULL_SHAPE, |set| set.selection);
        self.shape_tables.shape(index)
    }

    /// What `face` of `id`'s cell offers a neighbour to stand on; the whole face for an
    /// unknown id.
    pub fn support_offered(&self, id: BlockId, face: Face) -> FaceSupport {
        self.shape_set(id)
            .and_then(|set| set.support.get(face as usize).copied())
            .map_or(FaceSupport::Full, |reference| {
                self.shape_tables.support(reference)
            })
    }

    /// Whether `face` of `id`'s cell fully hides the neighbour face it touches; true for an
    /// unknown id.
    pub fn occludes(&self, id: BlockId, face: Face) -> bool {
        self.shape_set(id)
            .is_none_or(|set| set.occludes & (1 << face as u8) != 0)
    }

    /// Which faces of `id`'s cell fully hide the neighbour face they touch, one bit per face
    /// (`1 << face as u8`); all six for an unknown id.
    pub fn occluded_faces(&self, id: BlockId) -> u8 {
        self.shape_set(id).map_or(ALL_FACES, |set| set.occludes)
    }

    /// All four shapes of `id` (owned: for tools and tests; hot paths use the lookups above).
    pub fn state_shapes(&self, id: BlockId) -> Option<StateShapes> {
        Some(self.shape_tables.state_shapes(self.shape_set(id)?))
    }

    /// The declared shape set of each state of `block` (empty when the type declares none),
    /// in state index order (the snapshot writes them).
    pub fn type_shape_sets(&self, block: BlockType) -> &[u16] {
        self.types
            .get(usize::from(block.0))
            .map_or(&[], |entry| entry.state_sets.as_slice())
    }

    /// The corner variants of `block`'s states (step B3-6a): per state index, per corner of
    /// [`Corner::ALL`], its collision and selection shapes' indexes in the shape tables;
    /// empty for a type forming none.
    pub fn type_corner_shapes(&self, block: BlockType) -> &[[[u16; 2]; 4]] {
        self.types
            .get(usize::from(block.0))
            .map_or(&[], |entry| entry.corner_shapes.as_slice())
    }

    /// The connected variants of `block`'s states (ADR 0034 amendment of 2026-12-19): per
    /// state index, per mask, its collision and selection shapes' indexes; empty for a type
    /// that connects to nothing.
    pub fn type_connection_shapes(&self, block: BlockType) -> &[[[u16; 2]; CONNECTION_VARIANTS]] {
        self.types
            .get(usize::from(block.0))
            .map_or(&[], |entry| entry.connection_shapes.as_slice())
    }

    /// Whether `id`'s face `face` is one of its sides offered to connection group `group` (ADR
    /// 0041: a gate's left and right, across its facing, to the groups it `joins`). The offer
    /// does not depend on its other properties: opening a gate never changes its neighbours.
    pub fn offers_side(&self, id: BlockId, face: Face, group: &str) -> bool {
        let Some(entry) = self
            .block_type(id)
            .and_then(|block| self.types.get(usize::from(block.0)))
        else {
            return false;
        };
        let across = |front: Face| face != front && face != front.opposite();
        entry
            .joins
            .binary_search_by(|joined| joined.as_str().cmp(group))
            .is_ok()
            && matches!(face, Face::NegX | Face::PosX | Face::NegZ | Face::PosZ)
            && self.front_face(id).is_some_and(across)
    }

    /// The most sky light entering a cell of `id` (ADR 0042 amendment of 2026-12-20: light
    /// through leaves): its type's `sky_cap`, else [`MAX_LIGHT_LEVEL`] (no cap; air, a
    /// placeholder, an unknown id).
    #[must_use]
    pub fn sky_cap(&self, id: BlockId) -> u8 {
        self.state_of
            .get(usize::from(id.0))
            .copied()
            .flatten()
            .and_then(|state| self.types.get(usize::from(state.block.0))?.sky_cap)
            .unwrap_or(MAX_LIGHT_LEVEL)
    }

    /// The light `id` emits (ADR 0042): its state's, from its type's `light`; none for air, a
    /// placeholder, an unknown id or an untyped registry.
    #[must_use]
    pub fn emission(&self, id: BlockId) -> Emission {
        self.state_of
            .get(usize::from(id.0))
            .copied()
            .flatten()
            .and_then(|state| {
                self.types
                    .get(usize::from(state.block.0))?
                    .light
                    .get(usize::from(state.index))
                    .copied()
            })
            .unwrap_or(Emission::NONE)
    }

    /// What `id` takes from the block light entering it (ADR 0042 amendment of 2026-12-23): its
    /// state's, from its type's `dampens`; nothing for air, a placeholder, an unknown id.
    #[must_use]
    pub fn dampening(&self, id: BlockId) -> Dampening {
        self.state_of
            .get(usize::from(id.0))
            .copied()
            .flatten()
            .and_then(|state| {
                self.types
                    .get(usize::from(state.block.0))?
                    .dampens
                    .get(usize::from(state.index))
                    .copied()
            })
            .unwrap_or(Dampening::NONE)
    }

    /// What each state of type `block` takes from block light, in state index order; empty when
    /// none of its states takes any.
    #[must_use]
    pub fn type_dampening(&self, block: BlockType) -> &[Dampening] {
        self.types
            .get(usize::from(block.0))
            .map_or(&[], |entry| entry.dampens.as_slice())
    }

    /// Each state's light of type `block` (ADR 0042), in state index order; empty when none
    /// of its states emits.
    #[must_use]
    pub fn type_light(&self, block: BlockType) -> &[Emission] {
        self.types
            .get(usize::from(block.0))
            .map_or(&[], |entry| entry.light.as_slice())
    }

    /// Type `block`'s sky cap (ADR 0042 amendment of 2026-12-20), `None` without one.
    pub fn type_sky_cap(&self, block: BlockType) -> Option<u8> {
        self.types
            .get(usize::from(block.0))
            .and_then(|entry| entry.sky_cap)
    }

    /// Each state's movement surface of type `block` (ADR 0051), in state index order; empty
    /// when every state is ordinary ground.
    #[must_use]
    pub fn type_surface(&self, block: BlockType) -> &[Surface] {
        self.types
            .get(usize::from(block.0))
            .map_or(&[], |entry| entry.surface.as_slice())
    }

    /// The movement surface of state `id` (ADR 0051): ordinary ground for a state without one,
    /// and for an id absent from the registry (a body never stands on an unknown cell: the
    /// simulation stops it first).
    #[must_use]
    pub fn surface(&self, id: BlockId) -> Surface {
        self.state_of
            .get(usize::from(id.0))
            .copied()
            .flatten()
            .and_then(|state| {
                self.types
                    .get(usize::from(state.block.0))?
                    .surface
                    .get(usize::from(state.index))
                    .copied()
            })
            .unwrap_or(Surface::DEFAULT)
    }

    /// What each state of type `block` does to a body's motion (ADR 0051), in state index order;
    /// empty when none does anything.
    #[must_use]
    pub fn type_motion(&self, block: BlockType) -> &[Motion] {
        self.types
            .get(usize::from(block.0))
            .map_or(&[], |entry| entry.motion.as_slice())
    }

    /// What state `id` does to the motion of a body in it, on it or before it (ADR 0051).
    #[must_use]
    pub fn motion(&self, id: BlockId) -> Motion {
        let motion = || {
            let index = usize::from(self.state_index(id)?);
            self.type_motion(self.block_type(id)?).get(index).copied()
        };
        motion().unwrap_or(Motion::NONE)
    }

    /// For each direction ([`Face::ALL`](crate::Face::ALL)'s order), how many cells before its
    /// own the farthest-reaching block pushes that way; `None` when no block of this content
    /// moves bodies at all, so there is nothing to look for.
    #[must_use]
    pub const fn motion_reach(&self) -> Option<[u8; 6]> {
        self.motion_reach
    }

    /// How each state of type `block` is climbed (ADR 0051), in state index order; empty when
    /// none is.
    #[must_use]
    pub fn type_climb(&self, block: BlockType) -> &[Option<Climb>] {
        self.types
            .get(usize::from(block.0))
            .map_or(&[], |entry| entry.climb.as_slice())
    }

    /// How a body with its feet in the cell of state `id` climbs it (ADR 0051); `None` when it
    /// does not.
    #[must_use]
    pub fn climb(&self, id: BlockId) -> Option<Climb> {
        let index = usize::from(self.state_index(id)?);
        *self.type_climb(self.block_type(id)?).get(index)?
    }

    /// Type `block`'s fluid motion (ADR 0047), `None` when it is no fluid.
    #[must_use]
    pub fn type_fluid(&self, block: BlockType) -> Option<&FluidMotion> {
        self.types
            .get(usize::from(block.0))
            .and_then(|entry| entry.fluid.as_ref())
    }

    /// The fluid state `id` is (ADR 0047): its level and whether it falls; `None` for any id
    /// that is no fluid state.
    #[must_use]
    pub fn fluid(&self, id: BlockId) -> Option<FluidState> {
        self.fluid_of.get(usize::from(id.0)).copied().flatten()
    }

    /// The motion of the fluid `id` is a state of (ADR 0047), `None` for any other id.
    #[must_use]
    pub fn fluid_motion(&self, id: BlockId) -> Option<&FluidMotion> {
        self.type_fluid(self.block_type(id)?)
    }

    /// Whether type `block` declares `holds_fluid` (ADR 0047).
    #[must_use]
    pub fn type_holds_fluid(&self, block: BlockType) -> bool {
        self.types
            .get(usize::from(block.0))
            .is_some_and(|entry| entry.holds_fluid)
    }

    /// ADR 0047's pair rule: whether a fluid may share `cell`. Air holds any fluid. A part
    /// holds one only if its type declares `holds_fluid`, it is no fluid itself, and its
    /// collision is not the full cube (a full cube never holds one). A mixed cell holds a
    /// fluid only if both its parts do; an unknown id holds none.
    #[must_use]
    pub fn holds_fluid(&self, cell: Cell) -> bool {
        [cell.first, cell.second]
            .into_iter()
            .all(|id| id == BlockId::AIR || self.part_holds_fluid(id))
    }

    fn part_holds_fluid(&self, id: BlockId) -> bool {
        !self.is(id, BlockFlags::LIQUID)
            && self
                .block_type(id)
                .is_some_and(|block| self.type_holds_fluid(block))
            && !self.collision(id).is_full()
    }

    /// Whether `fluid` may lie in `cell` (ADR 0047): no fluid (air) always may; otherwise it
    /// must be a fluid state, in a cell that [holds fluid](Self::holds_fluid). Placing a block
    /// into a fluid cell keeps the fluid when this still holds, and displaces it otherwise.
    #[must_use]
    pub fn fits_fluid(&self, cell: Cell, fluid: BlockId) -> bool {
        fluid == BlockId::AIR || (self.is(fluid, BlockFlags::LIQUID) && self.holds_fluid(cell))
    }

    /// Type `block`'s branching (ADR 0034 amendment of 2026-12-21), `None` when it is none.
    #[must_use]
    pub fn type_branching(&self, block: BlockType) -> Option<&Branching> {
        self.types
            .get(usize::from(block.0))
            .and_then(|entry| entry.branching.as_ref())
    }

    /// The groups type `block`'s sides join (ADR 0041).
    pub fn type_joins(&self, block: BlockType) -> &[String] {
        self.types
            .get(usize::from(block.0))
            .map_or(&[], |entry| entry.joins.as_slice())
    }

    /// The property an interact swings for type `block` (ADR 0041), by index; `None` for none.
    pub fn type_swing(&self, block: BlockType) -> Option<u8> {
        self.types
            .get(usize::from(block.0))
            .and_then(|entry| entry.swing)
    }

    /// The face `id`'s block faces (its horizontal `facing`: north is -Z), `None` without one.
    pub fn front_face(&self, id: BlockId) -> Option<Face> {
        self.front_of.get(usize::from(id.0)).copied().flatten()
    }

    /// The state an interact turns `id` into (ADR 0041, the `swing` component): closed opens
    /// away from the player, toward the back when `actor_in_front` (the actor stands on the
    /// side the block faces), else toward the front; open closes. `None` for a block nothing
    /// swings.
    pub fn swung(&self, id: BlockId, actor_in_front: bool) -> Option<BlockId> {
        let block = self.block_type(id)?;
        let property = PropertyId(self.type_swing(block)?);
        let target = match self.value(id, property)? {
            0 if actor_in_front => 2,
            0 => 1,
            _ => 0,
        };
        self.with_property(id, property, target)
    }

    /// What a press does to type `block` (ADR 0041, the `interact` component); `None`: nothing.
    #[must_use]
    pub fn type_interact(&self, block: BlockType) -> Option<&Interact> {
        self.types
            .get(usize::from(block.0))
            .and_then(|entry| entry.interact.as_ref())
    }

    /// `id`'s press when it answers on `face` (`interact`'s `faces`), whether or not it changes
    /// anything from this state.
    #[must_use]
    pub fn interact_on(&self, id: BlockId, face: Face) -> Option<&Interact> {
        let interact = self.type_interact(self.block_type(id)?)?;
        let answers = interact.faces.is_empty()
            || interact
                .faces
                .get(usize::from(self.state_index(id)?))
                .is_some_and(|faces| faces & (1 << face as u8) != 0);
        answers.then_some(interact)
    }

    /// The state a press on `face` turns `id` into (ADR 0041, the `interact` component): one
    /// property changed, the others kept. `None` when the press changes nothing.
    #[must_use]
    pub fn pressed(&self, id: BlockId, face: Face) -> Option<BlockId> {
        let interact = self.interact_on(id, face)?;
        let property = PropertyId(interact.property);
        let to = *interact.next.get(usize::from(self.value(id, property)?))?;
        self.with_property(id, property, to?.into())
    }

    /// What type `block` leaves in its place, as declared (ADR 0033 amendment of 2026-12-23, the
    /// `becomes` component); `None`: nothing.
    #[must_use]
    pub fn type_remains(&self, block: BlockType) -> Option<&Remains> {
        self.entry(block).and_then(|entry| entry.remains.as_ref())
    }

    /// The state `id` leaves in its place when `loss` takes it, air for nothing: the default one
    /// of the block its type names, with, when it `keeps` them, `id`'s value of each property both
    /// blocks have, where the new one has that value too. Whether it stands there is the caller's
    /// to judge.
    #[must_use]
    pub fn left_by(&self, id: BlockId, loss: Loss) -> BlockId {
        self.remaining(id, loss).unwrap_or(BlockId::AIR)
    }

    fn remaining(&self, id: BlockId, loss: Loss) -> Option<BlockId> {
        let from = self.block_type(id)?;
        let remains = self.type_remains(from)?;
        let block = self.type_of(remains.left.get(loss as usize)?.as_ref()?)?;
        if remains.keeps {
            self.like(id, block)
        } else {
            self.default_state(block)
        }
    }

    /// The state of `block` that is as `id` is: its default one, with `id`'s value of each
    /// property both blocks have, where `block` has that value too. `None` for an unknown block.
    #[must_use]
    pub fn like(&self, id: BlockId, block: BlockType) -> Option<BlockId> {
        let from = self.block_type(id)?;
        let mut state = self.default_state(block)?;
        for (slot, property) in (0..).zip(self.properties(from)) {
            let kept = self
                .value_name(id, PropertyId(slot))
                .zip(self.property_id(block, &property.name))
                .and_then(|(value, same)| {
                    let values = &self.properties(block).get(usize::from(same.0))?.values;
                    let value = values.iter().position(|known| known == value)?;
                    self.with_property(state, same, u16::try_from(value).ok()?)
                });
            state = kept.unwrap_or(state);
        }
        Some(state)
    }

    /// Whether `block`'s connected variants are chosen by the cells below and above it (the
    /// `tapered` component, caves step C7).
    #[must_use]
    pub fn type_connects_vertically(&self, block: BlockType) -> bool {
        self.types
            .get(usize::from(block.0))
            .is_some_and(|entry| entry.connects_vertically)
    }

    /// Whether `block`'s sides also connect to full faces (its `connected` component).
    #[must_use]
    pub fn type_connects_full_faces(&self, block: BlockType) -> bool {
        self.types
            .get(usize::from(block.0))
            .is_some_and(|entry| entry.connects_full_faces)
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

    /// This registry without its types' aliases (step B1-5): what a snapshot carries, so what
    /// a network client runs with. Aliases (`aliases`, `value_aliases`) only serve the
    /// resolution of a world's rows (`game_content::assign_block_ids`); a world's registry
    /// keeps the content's, read by nothing, so it equals a snapshot's registry only
    /// `without_aliases`.
    #[must_use]
    pub fn without_aliases(&self) -> Self {
        let mut registry = self.clone();
        for entry in &mut registry.types {
            entry.aliases.clear();
            entry.value_aliases.clear();
        }
        registry
    }

    /// The block types as declared, in type order (empty for an untyped registry): what a
    /// world's registry is built with besides its rows (`game_content::assign_block_ids`).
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

/// The face to the left of `front` seen from it (the local frame's −X turned with it): a
/// quarter counter-clockwise seen from above.
fn left_of(front: Face) -> Face {
    match front {
        Face::NegZ => Face::NegX,
        Face::NegX => Face::PosZ,
        Face::PosZ => Face::PosX,
        Face::PosX => Face::NegZ,
        vertical => vertical,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn def(name: &str, flags: BlockFlags) -> BlockDef {
        BlockDef {
            name: name.to_owned(),
            flags,
            color: [0, 0, 0],
        }
    }

    fn solid() -> BlockFlags {
        BlockFlags::SOLID
            .union(BlockFlags::OPAQUE)
            .union(BlockFlags::BREAKABLE)
            .union(BlockFlags::PLACEABLE)
    }

    #[test]
    fn air_is_id_zero_and_ids_follow_definition_order() {
        let r = BlockRegistry::new(vec![
            def(AIR_NAME, BlockFlags::default()),
            def("mossholm:stone", solid()),
        ])
        .unwrap();
        assert_eq!(r.id_of(AIR_NAME), Some(BlockId::AIR));
        assert_eq!(r.id_of("mossholm:stone"), Some(BlockId(1)));
        assert_eq!(r.name(BlockId(1)), Some("mossholm:stone"));
        assert!(!r.is(BlockId::AIR, BlockFlags::SOLID));
        assert!(r.is(BlockId(1), BlockFlags::SOLID));
    }

    #[test]
    fn ids_and_iter_list_every_block_in_order() {
        let red = BlockDef {
            color: [200, 10, 20],
            ..def("mossholm:stone", solid())
        };
        let r = BlockRegistry::new(vec![
            def(AIR_NAME, BlockFlags::default()),
            red,
            def("mossholm:glass", BlockFlags::SOLID),
        ])
        .unwrap();
        let ids: Vec<BlockId> = r.ids().collect();
        assert_eq!(ids, [BlockId(0), BlockId(1), BlockId(2)]);
        let all: Vec<_> = r.iter().collect();
        assert_eq!(
            all,
            [
                (BlockId::AIR, AIR_NAME, BlockFlags::default(), [0, 0, 0]),
                (BlockId(1), "mossholm:stone", solid(), [200, 10, 20]),
                (BlockId(2), "mossholm:glass", BlockFlags::SOLID, [0, 0, 0]),
            ]
        );
        for (id, name, flags, color) in r.iter() {
            assert!(r.contains(id));
            assert_eq!(r.name(id), Some(name));
            assert_eq!(r.flags(id), flags);
            assert_eq!(r.color(id), Some(color));
        }
        assert!(!r.contains(BlockId(3)));
        assert!(!r.contains(BlockId(u16::MAX)));
    }

    #[test]
    fn unknown_id_is_solid_opaque_and_untouchable() {
        let r = BlockRegistry::new(vec![def(AIR_NAME, BlockFlags::default())]).unwrap();
        let flags = r.flags(BlockId(42));
        assert_eq!(flags, BlockFlags::UNKNOWN_BLOCK);
        assert!(flags.contains(BlockFlags::SOLID) && flags.contains(BlockFlags::OPAQUE));
        assert!(!flags.contains(BlockFlags::BREAKABLE) && !flags.contains(BlockFlags::PLACEABLE));
        assert_eq!(r.name(BlockId(42)), None);
    }

    #[test]
    fn state_keys_are_registered_canonical_and_found_by_key() {
        let registry = BlockRegistry::new(vec![
            def(AIR_NAME, BlockFlags::default()),
            def("mossholm:oak_log[axis=x]", solid()),
            def("mossholm:oak_log[axis=y]", solid()),
            def("mossholm:furnace[facing=north,lit=false]", solid()),
        ])
        .unwrap();
        assert_eq!(registry.id_of("mossholm:oak_log[axis=y]"), Some(BlockId(2)));
        assert_eq!(
            registry.id_of("mossholm:furnace[facing=north,lit=false]"),
            Some(BlockId(3))
        );
        assert_eq!(registry.id_of("mossholm:oak_log"), None, "exact keys only");
        assert_eq!(registry.id_of(AIR_NAME), Some(BlockId::AIR));
        // One state, one key: unsorted properties are refused, and so is a malformed list.
        assert_eq!(
            BlockRegistry::new(vec![
                def(AIR_NAME, BlockFlags::default()),
                def("mossholm:furnace[lit=false,facing=north]", solid()),
            ]),
            Err(RegistryError::NotCanonical(
                "mossholm:furnace[lit=false,facing=north]".into()
            ))
        );
        for bad in [
            "mossholm:log[]",
            "mossholm:log[axis]",
            "mossholm:log[axis=y",
            "mossholm:log[a=b,a=c]",
        ] {
            assert_eq!(
                BlockRegistry::new(vec![
                    def(AIR_NAME, BlockFlags::default()),
                    def(bad, solid())
                ]),
                Err(RegistryError::InvalidName(bad.into())),
                "{bad}"
            );
        }
    }

    #[test]
    fn rejects_invalid_registries() {
        assert_eq!(BlockRegistry::new(vec![]), Err(RegistryError::Empty));
        assert_eq!(
            BlockRegistry::new(vec![def("mossholm:stone", solid())]),
            Err(RegistryError::FirstNotAir("mossholm:stone".into()))
        );
        assert_eq!(
            BlockRegistry::new(vec![
                def(AIR_NAME, BlockFlags::default()),
                def("mossholm:stone", solid()),
                def("mossholm:stone", solid()),
            ]),
            Err(RegistryError::Duplicate("mossholm:stone".into()))
        );
        for bad in [
            "stone",
            "Core:stone",
            "core:",
            ":stone",
            "mossholm:st-one",
            "a:b:c",
        ] {
            assert_eq!(
                BlockRegistry::new(vec![
                    def(AIR_NAME, BlockFlags::default()),
                    def(bad, solid())
                ]),
                Err(RegistryError::InvalidName(bad.into())),
                "{bad}"
            );
        }
    }

    #[test]
    fn rejects_long_names_and_unknown_flags() {
        let air = || def(AIR_NAME, BlockFlags::default());
        let longest = format!(
            "mossholm:{}",
            "a".repeat(MAX_BLOCK_NAME_LEN - "mossholm:".len())
        );
        assert!(BlockRegistry::new(vec![air(), def(&longest, solid())]).is_ok());
        let long = format!("{longest}a");
        assert_eq!(
            BlockRegistry::new(vec![air(), def(&long, solid())]),
            Err(RegistryError::NameTooLong {
                start: long.chars().take(32).collect(),
                len: MAX_BLOCK_NAME_LEN + 1,
            })
        );
        // Checked before anything else: a long first name is not echoed by `FirstNotAir`.
        assert!(matches!(
            BlockRegistry::new(vec![def(&long, solid())]),
            Err(RegistryError::NameTooLong { .. })
        ));
        // Every bit of the byte is a flag since `LIQUID` (ADR 0047): a fluid is never solid nor
        // opaque.
        let known_but_fluid = BlockFlags(BlockFlags::KNOWN.0 & !BlockFlags::LIQUID.0);
        assert!(BlockRegistry::new(vec![air(), def("mossholm:x", known_but_fluid)]).is_ok());
        assert_eq!(
            BlockRegistry::new(vec![air(), def("mossholm:x", BlockFlags::KNOWN)]),
            Err(RegistryError::FluidFlags("mossholm:x".into()))
        );
        assert!(
            BlockRegistry::new(vec![air(), def("mossholm:x", BlockFlags::LIQUID)]).is_ok(),
            "an untyped registry knows no types to check a fluid against"
        );
    }

    #[test]
    fn a_name_is_two_valid_parts() {
        for ok in ["core", "my_mod2", "_"] {
            assert!(is_valid_name_part(ok), "{ok}");
            assert!(is_valid_name(&format!("{ok}:stone")), "{ok}");
        }
        for bad in ["", "Core", "my-mod", "a:b", "my mod", "é"] {
            assert!(!is_valid_name_part(bad), "{bad}");
            assert!(!is_valid_name(&format!("{bad}:stone")), "{bad}");
        }
    }

    #[test]
    fn caps_at_65536_blocks() {
        let mut defs = vec![def(AIR_NAME, BlockFlags::default())];
        defs.extend((1..=65_536).map(|i| def(&format!("test:b{i}"), solid())));
        assert_eq!(
            BlockRegistry::new(defs),
            Err(RegistryError::TooMany(65_537))
        );
    }

    proptest! {
        #[test]
        fn name_and_id_round_trip(count in 1usize..200, pick in any::<prop::sample::Index>()) {
            let mut defs = vec![def(AIR_NAME, BlockFlags::default())];
            defs.extend((1..count).map(|i| def(&format!("test:b{i}"), solid())));
            let r = BlockRegistry::new(defs).unwrap();
            let id = BlockId(u16::try_from(pick.index(r.len())).unwrap());
            prop_assert_eq!(r.id_of(r.name(id).unwrap()), Some(id));
        }
    }
}
