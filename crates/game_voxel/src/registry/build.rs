//! Builds a registry from its definitions, its types and its tags, or says why it cannot.

use std::collections::BTreeMap;

use super::shapes::ShapeTables;
use super::state::{
    BlockTagDef, BlockType, BlockTypeDef, RowState, StateRef, TypeEntry, TypeError,
};
use super::state_key::StateKey;
use super::{
    BlockDef, BlockFlags, BlockRegistry, MAX_BLOCK_NAME_LEN, RegistryError, SignalTable,
    is_air_name, is_valid_name,
};
use crate::chunk::storage::BlockId;
use crate::fluid::FluidState;
use crate::shape::{CONNECTION_VARIANTS, StateShapes};
use crate::spatial::raycast::Face;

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
            signals: SignalTable::default(),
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
    /// sets then its corner variants' shapes, then each id's set (its state's, or
    /// its flags'). Run again when the types are attached.
    fn build_shapes(&mut self) -> Result<(), RegistryError> {
        let mut tables = ShapeTables::default();
        for entry in &mut self.types {
            entry.state_sets = entry
                .shapes
                .iter()
                .map(|shapes| tables.intern(shapes))
                .collect::<Result<_, _>>()?;
            // Each state's corner variants, right after its type's sets.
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
        // It tells the blocks that conduct and those that are walls by their shapes.
        self.signals = SignalTable::of(self);
        Ok(())
    }

    /// A typed registry (ADR 0033): `defs` as [`BlockRegistry::new`], and `types`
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

    /// A typed registry whose rows' states are given (ADR 0033: a world's rows
    /// resolved by the current content, `game_content::blocks::assign_block_ids`): `rows[i]` is the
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
            // A field does nothing to what this is asked for: who asks finds it in the world.
            let moves = |motion: &crate::motion::Motion| {
                motion.drag.is_some() || motion.carry.is_some() || motion.lift.is_some()
            };
            if entry.motion.iter().any(moves) {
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
        // The types each one stands on, by name, and the tags it names by index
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
        let level = u8::try_from(read(crate::fluid::FLUID_LEVEL)?).ok()?;
        let falling = read(crate::fluid::FLUID_FALLING)? == 1;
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

    /// This registry without its types' aliases: what a snapshot carries, so what
    /// a network client runs with. Aliases (`aliases`, `property_aliases`, `value_aliases`) only serve the
    /// resolution of a world's rows (`game_content::blocks::assign_block_ids`); a world's registry
    /// keeps the content's, read by nothing, so it equals a snapshot's registry only
    /// `without_aliases`.
    #[must_use]
    pub fn without_aliases(&self) -> Self {
        let mut registry = self.clone();
        for entry in &mut registry.types {
            entry.aliases.clear();
            entry.property_aliases.clear();
            entry.value_aliases.clear();
        }
        registry
    }
}

/// The face to the left of `front` seen from it (the local frame's −X turned with it): a
/// quarter counter-clockwise seen from above.
pub(super) fn left_of(front: Face) -> Face {
    match front {
        Face::NegZ => Face::NegX,
        Face::NegX => Face::PosZ,
        Face::PosZ => Face::PosX,
        Face::PosX => Face::NegZ,
        vertical => vertical,
    }
}
