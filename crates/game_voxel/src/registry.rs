//! Block registry: what each `BlockId` *is*, loaded from content packs instead of hard-coded
//! (report "Modular content and voxel mods", ADR 0009).
//!
//! A block has three identities: its namespaced name (`core:stone`, stable on disk and in
//! content files), its `BlockId` (index in this registry), and its flags (looked up by id
//! in flat tables, cheap enough for the mesher and the simulation's inner loops).

use crate::chunk::storage::BlockId;

/// Name of the block that must be registered first, as `BlockId(0)`.
pub const AIR_NAME: &str = "core:air";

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
    /// Players may place it.
    pub const PLACEABLE: Self = Self(1 << 3);
    /// Placeholder for an id whose definition is missing (removed pack, unknown id).
    pub const UNKNOWN: Self = Self(1 << 4);

    /// What an id without definition behaves like: solid and opaque so nothing falls through
    /// or shows holes, never breakable nor placeable so the original block survives untouched.
    pub const UNKNOWN_BLOCK: Self = Self(Self::SOLID.0 | Self::OPAQUE.0 | Self::UNKNOWN.0);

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
    /// Namespaced name, `namespace:path`, both parts in `[a-z0-9_]`, e.g. `core:stone`.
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
    #[error("the first block must be `{AIR_NAME}`, found `{0}`")]
    FirstNotAir(String),
    #[error("the registry is empty: `{AIR_NAME}` is required")]
    Empty,
    #[error("block `{0}` is defined twice")]
    Duplicate(String),
    #[error("invalid block name `{0}`: expected `namespace:path` with `[a-z0-9_]` parts")]
    InvalidName(String),
    #[error("{0} blocks exceed the 65536 a `BlockId` can address")]
    TooMany(usize),
}

/// Blocks indexed by `BlockId`. Built once at load; immutable afterwards, so the simulation
/// can hold it as a shared resource and client and server can compare it by hash.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BlockRegistry {
    names: Vec<String>,
    flags: Vec<BlockFlags>,
    colors: Vec<[u8; 3]>,
}

impl BlockRegistry {
    /// Assigns `BlockId(i)` to `defs[i]`. The caller decides the order (the content loader
    /// makes it deterministic, and later the world's persisted name table fixes it).
    pub fn new(defs: Vec<BlockDef>) -> Result<Self, RegistryError> {
        match defs.first() {
            None => return Err(RegistryError::Empty),
            Some(first) if first.name != AIR_NAME => {
                return Err(RegistryError::FirstNotAir(first.name.clone()));
            }
            Some(_) => {}
        }
        if defs.len() > usize::from(u16::MAX) + 1 {
            return Err(RegistryError::TooMany(defs.len()));
        }
        let mut seen = std::collections::BTreeSet::new();
        for def in &defs {
            if !is_valid_name(&def.name) {
                return Err(RegistryError::InvalidName(def.name.clone()));
            }
            if !seen.insert(def.name.as_str()) {
                return Err(RegistryError::Duplicate(def.name.clone()));
            }
        }
        let mut registry = Self {
            names: Vec::with_capacity(defs.len()),
            flags: Vec::with_capacity(defs.len()),
            colors: Vec::with_capacity(defs.len()),
        };
        for def in defs {
            registry.names.push(def.name);
            registry.flags.push(def.flags);
            registry.colors.push(def.color);
        }
        Ok(registry)
    }

    pub fn len(&self) -> usize {
        self.names.len()
    }

    /// Never true: `core:air` is always registered.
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

    // ponytail: linear scan; names are looked up at load time only. Add a BTreeMap index
    // if a hot path ever needs it.
    pub fn id_of(&self, name: &str) -> Option<BlockId> {
        let index = self.names.iter().position(|n| n == name)?;
        // `new` caps the length at 65536, so every index fits in u16.
        u16::try_from(index).ok().map(BlockId)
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
            def("core:stone", solid()),
        ])
        .unwrap();
        assert_eq!(r.id_of(AIR_NAME), Some(BlockId::AIR));
        assert_eq!(r.id_of("core:stone"), Some(BlockId(1)));
        assert_eq!(r.name(BlockId(1)), Some("core:stone"));
        assert!(!r.is(BlockId::AIR, BlockFlags::SOLID));
        assert!(r.is(BlockId(1), BlockFlags::SOLID));
    }

    #[test]
    fn ids_and_iter_list_every_block_in_order() {
        let red = BlockDef {
            color: [200, 10, 20],
            ..def("core:stone", solid())
        };
        let r = BlockRegistry::new(vec![
            def(AIR_NAME, BlockFlags::default()),
            red,
            def("core:glass", BlockFlags::SOLID),
        ])
        .unwrap();
        let ids: Vec<BlockId> = r.ids().collect();
        assert_eq!(ids, [BlockId(0), BlockId(1), BlockId(2)]);
        let all: Vec<_> = r.iter().collect();
        assert_eq!(
            all,
            [
                (BlockId::AIR, AIR_NAME, BlockFlags::default(), [0, 0, 0]),
                (BlockId(1), "core:stone", solid(), [200, 10, 20]),
                (BlockId(2), "core:glass", BlockFlags::SOLID, [0, 0, 0]),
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
    fn rejects_invalid_registries() {
        assert_eq!(BlockRegistry::new(vec![]), Err(RegistryError::Empty));
        assert_eq!(
            BlockRegistry::new(vec![def("core:stone", solid())]),
            Err(RegistryError::FirstNotAir("core:stone".into()))
        );
        assert_eq!(
            BlockRegistry::new(vec![
                def(AIR_NAME, BlockFlags::default()),
                def("core:stone", solid()),
                def("core:stone", solid()),
            ]),
            Err(RegistryError::Duplicate("core:stone".into()))
        );
        for bad in [
            "stone",
            "Core:stone",
            "core:",
            ":stone",
            "core:st-one",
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
