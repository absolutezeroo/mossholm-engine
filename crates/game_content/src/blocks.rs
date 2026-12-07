//! `blocks.ron`: block definitions, their validation, and the `core` registry.

use std::collections::BTreeSet;

use game_voxel::{AIR_NAME, BlockDef, BlockFlags, BlockRegistry, is_valid_name};
use serde::Deserialize;

use crate::{CORE_PACK_ID, ContentError, LoadError, PackManifest, ParseError, parse_ron};

/// One entry of `blocks.ron`, which is a list of them:
///
/// ```ron
/// [
///     (name: "core:stone", color: (140, 145, 158)),
///     (name: "core:bedrock", breakable: false, placeable: false, color: (48, 48, 52)),
/// ]
/// ```
///
/// `name` is the full `namespace:path` name rather than a bare path: it is the same string
/// as in the world's name table and in other packs' references, so it can be searched for,
/// and a later override of another pack's block is written the same way.
/// Omitted flags default to a standard full cube (all `true`); `color` is required.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockEntry {
    pub name: String,
    #[serde(default = "yes")]
    pub solid: bool,
    #[serde(default = "yes")]
    pub opaque: bool,
    #[serde(default = "yes")]
    pub breakable: bool,
    #[serde(default = "yes")]
    pub placeable: bool,
    /// sRGB, 0-255.
    pub color: [u8; 3],
}

fn yes() -> bool {
    true
}

impl BlockEntry {
    fn to_def(&self) -> BlockDef {
        let flag = |on: bool, f: BlockFlags| if on { f } else { BlockFlags::default() };
        BlockDef {
            name: self.name.clone(),
            flags: flag(self.solid, BlockFlags::SOLID)
                .union(flag(self.opaque, BlockFlags::OPAQUE))
                .union(flag(self.breakable, BlockFlags::BREAKABLE))
                .union(flag(self.placeable, BlockFlags::PLACEABLE)),
            color: self.color,
        }
    }
}

/// Parses `blocks.ron` (syntax, types, unknown fields). Rules are checked by [`validate`].
pub fn parse_blocks(src: &str) -> Result<Vec<BlockEntry>, ParseError> {
    parse_ron(src)
}

/// Checks the rules serde cannot, and returns **every** violation (empty = valid):
/// manifest and dependency ids, block names, namespace = pack id, duplicates.
#[must_use]
pub fn validate(pack: &PackManifest, blocks: &[BlockEntry]) -> Vec<ContentError> {
    let mut errors = Vec::new();
    pack.check(&mut errors);
    let mut seen = BTreeSet::new();
    for block in blocks {
        match block.name.split_once(':') {
            Some((ns, _)) if is_valid_name(&block.name) => {
                if ns != pack.id {
                    errors.push(ContentError::WrongNamespace {
                        name: block.name.clone(),
                        pack: pack.id.clone(),
                    });
                }
            }
            _ => errors.push(ContentError::InvalidName(block.name.clone())),
        }
        if !seen.insert(block.name.as_str()) {
            errors.push(ContentError::Duplicate(block.name.clone()));
        }
    }
    errors
}

/// Builds the registry from the `core` pack alone.
///
/// Id order: `core:air` is `BlockId(0)`, the other blocks follow **sorted by name** (never
/// file or `HashMap` order), so the same content always gives the same ids. Until the world's
/// persisted name table exists (step C1), adding a block may shift the ids after it.
pub fn build_core_registry(
    pack: &PackManifest,
    blocks: &[BlockEntry],
) -> Result<BlockRegistry, LoadError> {
    let mut errors = validate(pack, blocks);
    if pack.id != CORE_PACK_ID {
        errors.push(ContentError::NotCore(pack.id.clone()));
    } else if !blocks.iter().any(|b| b.name == AIR_NAME) {
        errors.push(ContentError::MissingAir);
    }
    if !errors.is_empty() {
        return Err(LoadError::Invalid(errors));
    }
    let mut defs: Vec<BlockDef> = blocks.iter().map(BlockEntry::to_def).collect();
    // `false` sorts before `true`: air first, then by name (names are unique, validated).
    defs.sort_by(|a, b| (a.name != AIR_NAME, &a.name).cmp(&(b.name != AIR_NAME, &b.name)));
    Ok(BlockRegistry::new(defs)?)
}

/// Parses, validates and builds the `core` registry from the contents of `pack.ron` and
/// `blocks.ron`.
pub fn load_core_pack(manifest: &str, blocks: &str) -> Result<BlockRegistry, LoadError> {
    let pack = crate::parse_manifest(manifest).map_err(LoadError::Manifest)?;
    let blocks = parse_blocks(blocks).map_err(LoadError::Blocks)?;
    build_core_registry(&pack, &blocks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_manifest;
    use game_voxel::BlockId;

    const CORE_MANIFEST: &str = include_str!("../../../content/core/pack.ron");
    const CORE_BLOCKS: &str = include_str!("../../../content/core/blocks.ron");

    fn core() -> PackManifest {
        parse_manifest(r#"(id: "core", version: "0.1.0", api_version: 1)"#).unwrap()
    }

    fn entry(name: &str) -> BlockEntry {
        BlockEntry {
            name: name.to_owned(),
            solid: true,
            opaque: true,
            breakable: true,
            placeable: true,
            color: [1, 2, 3],
        }
    }

    #[test]
    fn shipped_core_pack_loads() {
        let r = load_core_pack(CORE_MANIFEST, CORE_BLOCKS).unwrap();
        let names: Vec<_> = (0..r.len())
            .map(|i| r.name(BlockId(u16::try_from(i).unwrap())).unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "core:air",
                "core:bedrock",
                "core:dirt",
                "core:grass",
                "core:sand",
                "core:stone"
            ]
        );
        assert_eq!(r.flags(BlockId::AIR), BlockFlags::default());
        let bedrock = r.flags(r.id_of("core:bedrock").unwrap());
        assert!(bedrock.contains(BlockFlags::SOLID.union(BlockFlags::OPAQUE)));
        assert!(
            !bedrock.contains(BlockFlags::BREAKABLE) && !bedrock.contains(BlockFlags::PLACEABLE)
        );
        let grass = r.id_of("core:grass").unwrap();
        assert!(r.is(grass, BlockFlags::BREAKABLE) && r.is(grass, BlockFlags::PLACEABLE));
        assert_eq!(r.color(grass), Some([115, 199, 84]));
    }

    #[test]
    fn flags_default_to_a_full_cube() {
        let blocks = parse_blocks(r#"[(name: "core:x", color: (1, 2, 3))]"#).unwrap();
        assert_eq!(blocks, [entry("core:x")]);
    }

    #[test]
    fn misspelled_field_is_rejected_with_position() {
        let err = parse_blocks("[\n  (name: \"core:x\", color: (1, 2, 3)),\n  (name: \"core:y\", sold: false, color: (1, 2, 3)),\n]")
            .unwrap_err();
        assert!(err.message.contains("sold"), "{err}");
        assert_eq!(err.line, 3, "{err}");
        let shown = LoadError::Blocks(err).to_string();
        assert!(shown.starts_with("blocks.ron:3:"), "{shown}");
    }

    #[test]
    fn missing_color_is_rejected() {
        let err = parse_blocks(r#"[(name: "core:x")]"#).unwrap_err();
        assert!(err.message.contains("color"), "{err}");
    }

    #[test]
    fn duplicate_is_reported() {
        let errors = validate(&core(), &[entry("core:x"), entry("core:x")]);
        assert_eq!(errors, [ContentError::Duplicate("core:x".into())]);
    }

    #[test]
    fn wrong_namespace_is_reported() {
        let errors = validate(&core(), &[entry("other:x")]);
        assert_eq!(
            errors,
            [ContentError::WrongNamespace {
                name: "other:x".into(),
                pack: "core".into()
            }]
        );
    }

    #[test]
    fn invalid_names_are_reported() {
        for bad in ["stone", "core:Stone", "core:", "core:st-one", "core:a:b"] {
            assert_eq!(
                validate(&core(), &[entry(bad)]),
                [ContentError::InvalidName(bad.into())],
                "{bad}"
            );
        }
    }

    #[test]
    fn reports_every_error_at_once() {
        let pack = parse_manifest(
            r#"(id: "Bad-Id", version: "1.0.0", api_version: 1, depends: [(id: "no way", version: "*")])"#,
        )
        .unwrap();
        let errors = validate(&pack, &[entry("bad"), entry("core:x"), entry("core:x")]);
        assert_eq!(
            errors,
            [
                ContentError::InvalidPackId("Bad-Id".into()),
                ContentError::InvalidDependencyId("no way".into()),
                ContentError::InvalidName("bad".into()),
                ContentError::WrongNamespace {
                    name: "core:x".into(),
                    pack: "Bad-Id".into()
                },
                ContentError::WrongNamespace {
                    name: "core:x".into(),
                    pack: "Bad-Id".into()
                },
                ContentError::Duplicate("core:x".into()),
            ]
        );
        let shown = LoadError::Invalid(errors).to_string();
        assert!(
            shown.starts_with("6 content error(s):\n  - invalid pack id"),
            "{shown}"
        );
    }

    #[test]
    fn core_registry_needs_core_and_air() {
        assert_eq!(
            build_core_registry(&core(), &[entry("core:x")]),
            Err(LoadError::Invalid(vec![ContentError::MissingAir]))
        );
        let mut other = core();
        other.id = "other".into();
        assert_eq!(
            build_core_registry(&other, &[entry("other:x")]),
            Err(LoadError::Invalid(vec![ContentError::NotCore(
                "other".into()
            )]))
        );
    }

    #[test]
    fn ids_do_not_depend_on_file_order() {
        let mut blocks = vec![
            entry("core:b"),
            entry("core:a"),
            entry(AIR_NAME),
            entry("core:c"),
        ];
        let first = build_core_registry(&core(), &blocks).unwrap();
        blocks.reverse();
        assert_eq!(build_core_registry(&core(), &blocks).unwrap(), first);
        assert_eq!(first.id_of(AIR_NAME), Some(BlockId::AIR));
        assert_eq!(first.id_of("core:a"), Some(BlockId(1)));
        assert_eq!(first.id_of("core:c"), Some(BlockId(3)));
    }
}
