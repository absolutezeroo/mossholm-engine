//! Reads the packs' appearance and texture files, every error collected.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::{AIR_NAME, BlockFlags, BlockRegistry};

use super::check::{EntryAt, check_connect, check_entry, check_states};
use super::entry::AppearanceEntry;
use super::playing::GlowTexture;
use super::turned::{file_name_of, takes_filled_afar, takes_offset, takes_translucent};
use super::{PackLooks, model, moving};
use crate::texture_meta::{
    GLOW_SUFFIX, TEXTURE_META_EXTENSION, TextureAnimation, TextureMeta, Tiling,
};
use crate::{ContentError, blocks::BlockTag, file_stem, line_of, parse_ron_with};

/// A pack's textures, or every pack's: the names an appearance may use.
#[derive(Default)]
pub(super) struct TextureSet {
    /// Each with what its `.mossmeta` says (nothing without one).
    names: BTreeMap<String, TextureMeta>,
    /// The glows, by the name of the texture they are over.
    glows: BTreeMap<String, GlowTexture>,
}

/// The same, sorted out for the layers.
#[derive(Default)]
pub(super) struct PackTextures {
    pub(super) names: BTreeSet<String>,
    pub(super) animations: BTreeMap<String, TextureAnimation>,
    pub(super) tilings: BTreeMap<String, Tiling>,
    pub(super) glows: BTreeMap<String, GlowTexture>,
}

impl TextureSet {
    pub(super) fn contains(&self, name: &str) -> bool {
        self.names.contains_key(name)
    }

    /// Whether it plays, or its glow does.
    pub(super) fn is_animated(&self, name: &str) -> bool {
        let glow = self.glows.get(name);
        self.names
            .get(name)
            .is_some_and(|meta| meta.animation.is_some())
            || glow.is_some_and(|glow| glow.animation.is_some())
    }

    pub(super) fn has_tiles(&self, name: &str) -> bool {
        self.names
            .get(name)
            .is_some_and(|meta| meta.tiles.is_some())
    }

    pub(super) fn glows(&self, name: &str) -> bool {
        self.glows.contains_key(name)
    }

    pub(super) fn split(self) -> PackTextures {
        let mut split = PackTextures {
            glows: self.glows,
            ..PackTextures::default()
        };
        for (name, meta) in self.names {
            split.names.insert(name.clone());
            if let Some(animation) = meta.animation {
                split.animations.insert(name.clone(), animation);
            }
            if let Some(tiles) = meta.tiles {
                split.tilings.insert(name, tiles);
            }
        }
        split
    }

    /// Takes the `<name>_glow` textures out of the names, each beside the texture it is over.
    fn take_glows(&mut self, shown: impl Fn(&str) -> String, errors: &mut Vec<ContentError>) {
        let glows: Vec<String> = self
            .names
            .keys()
            .filter(|name| name.ends_with(GLOW_SUFFIX))
            .cloned()
            .collect();
        for texture in glows {
            let meta = self.names.remove(&texture).unwrap_or_default();
            let base = texture.strip_suffix(GLOW_SUFFIX).unwrap_or_default();
            let glow = meta.glow.unwrap_or_default();
            let over = self.names.get(base);
            let problem = match over {
                None => Some(("png", "the texture it is the glow of beside it")),
                Some(_) if meta.tiles.is_some() => Some((
                    TEXTURE_META_EXTENSION,
                    "no `tiles`: a glow has those of its texture",
                )),
                Some(over)
                    if meta.animation.is_some()
                        && (over.animation.is_some() || over.tiles.is_some()) =>
                {
                    Some((
                        TEXTURE_META_EXTENSION,
                        "no `animation`: the glow of a texture with frames or tiles follows them",
                    ))
                }
                Some(_) if glow.strength > 100 => {
                    Some((TEXTURE_META_EXTENSION, "a glow's `strength` of 0 to 100"))
                }
                Some(_) => None,
            };
            if let Some((extension, expected)) = problem {
                errors.push(ContentError::OutOfRange {
                    at: shown(&format!("{texture}.{extension}")),
                    expected,
                });
            }
            let base = base.to_owned();
            self.glows.insert(
                base,
                GlowTexture {
                    texture,
                    glow,
                    animation: meta.animation,
                },
            );
        }
        for (name, _) in self.names.iter().filter(|(_, meta)| meta.glow.is_some()) {
            errors.push(ContentError::OutOfRange {
                at: shown(&format!("{name}.{TEXTURE_META_EXTENSION}")),
                expected: "`glow` only beside a `<name>_glow.png`",
            });
        }
    }
}

/// Every pack's entries (their texture names qualified by their pack), the block names that
/// have a file, and every pack's textures, qualified.
pub(super) fn read_packs<S: AsRef<str>>(
    packs: &[PackLooks<'_, S>],
    registry: Option<&BlockRegistry>,
    errors: &mut Vec<ContentError>,
) -> (
    BTreeMap<String, AppearanceEntry>,
    BTreeSet<String>,
    TextureSet,
) {
    let (mut entries, mut files_of, mut qualified) =
        (BTreeMap::new(), BTreeSet::new(), TextureSet::default());
    for pack in packs {
        let textures = texture_set(pack, errors);
        let (found, files) = read_entries(
            pack.dir,
            pack.id,
            registry,
            pack.appearance_files,
            &textures,
            pack.tags,
            errors,
        );
        for (name, mut entry) in found {
            entry.qualify(pack.id);
            entries.insert(name, entry);
        }
        let full = |name: String| format!("{}:{name}", pack.id);
        qualified.names.extend(
            textures
                .names
                .into_iter()
                .map(|(name, meta)| (full(name), meta)),
        );
        qualified
            .glows
            .extend(textures.glows.into_iter().map(|(name, glow)| {
                let texture = full(glow.texture);
                (full(name), GlowTexture { texture, ..glow })
            }));
        files_of.extend(files);
    }
    (entries, files_of, qualified)
}

/// Each appearance file parsed and checked, by block name; with a `registry`, a file naming
/// no block of it (or a placeholder) is an error and skipped. Also the names that have a
/// file, parsed or not (a file that does not parse is reported once, not also as missing).
fn read_entries<S: AsRef<str>>(
    pack_dir: &str,
    pack_id: &str,
    registry: Option<&BlockRegistry>,
    appearance_files: &[(S, S)],
    textures: &TextureSet,
    tags: &BTreeMap<String, BlockTag>,
    errors: &mut Vec<ContentError>,
) -> (BTreeMap<String, AppearanceEntry>, BTreeSet<String>) {
    // implicit_some: the file writes `tint: (..)`, not `tint: Some((..))`.
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    let mut entries = BTreeMap::new();
    let mut files_of = BTreeSet::new();
    for (path, src) in appearance_files {
        let (path, src) = (path.as_ref(), src.as_ref());
        let file = format!("{pack_dir}/assets/blocks/{path}");
        let Some(stem) = file_stem(path, "ron") else {
            errors.push(ContentError::InvalidFileName {
                file,
                extension: "ron",
            });
            continue;
        };
        let name = format!("{pack_id}:{stem}");
        if name == AIR_NAME {
            errors.push(ContentError::OutOfRange {
                at: file,
                expected: "no appearance for `mossholm:air`, which is never drawn",
            });
            continue;
        }
        if let Some(registry) = registry {
            // A world's placeholder for a block no pack defines (ADR 0009) is not a block of
            // this pack either.
            let known = registry.type_of(&name).is_some()
                || registry
                    .id_of(&name)
                    .is_some_and(|id| !registry.is(id, BlockFlags::UNKNOWN));
            if !known {
                errors.push(ContentError::UnknownBlock { at: file, name });
                continue;
            }
        }
        files_of.insert(name.clone());
        match parse_ron_with::<AppearanceEntry>(&options, src) {
            Ok(entry) => {
                let origin = EntryAt {
                    pack_dir,
                    file: &file,
                    block: &name,
                    src,
                };
                check_entry(&origin, &entry, textures, errors);
                // Only a tapered stack says which part a segment is.
                let tapered = |registry: &BlockRegistry| {
                    registry
                        .type_of(&name)
                        .is_some_and(|block| registry.type_connects_vertically(block))
                };
                let in_parts = entry.drawings().any(|look| look.extras.parts.is_some());
                if in_parts && registry.is_some_and(|registry| !tapered(registry)) {
                    let at = match line_of(src, "parts:") {
                        Some(line) => format!("{file}:{line}: parts"),
                        None => format!("{file}: parts"),
                    };
                    errors.push(ContentError::OutOfRange {
                        at,
                        expected: "`parts` only on a `tapered` block, whose stack names its parts",
                    });
                }
                let fluid = |registry: &BlockRegistry| {
                    registry
                        .type_of(&name)
                        .and_then(|block| registry.default_state(block))
                        .is_some_and(|id| registry.fluid(id).is_some())
                };
                if entry.fluid.is_some() && registry.is_some_and(|registry| !fluid(registry)) {
                    let at = match line_of(src, "fluid:") {
                        Some(line) => format!("{file}:{line}: fluid"),
                        None => format!("{file}: fluid"),
                    };
                    errors.push(ContentError::OutOfRange {
                        at,
                        expected: "`fluid` only on a block with the `fluid` component",
                    });
                }
                if let (Some(offset), Some(registry)) = (entry.offset, registry)
                    && !registry.ids().any(|id| {
                        file_name_of(registry, id) == name
                            && takes_offset(registry, id, offset.offset())
                    })
                {
                    errors.push(ContentError::OutOfRange {
                        at: origin.at("offset:", "offset"),
                        expected: "`offset` only on a block with a `shape` that hides none of its \
                                   neighbours' faces, no branch and none that turns by less than \
                                   a quarter turn; on one of several cells, only `column: true` \
                                   with every cell above or under the first",
                    });
                }
                if let Some(registry) = registry
                    && entry.drawings().any(|look| look.translucent)
                    && registry.ids().any(|id| {
                        file_name_of(registry, id) == name && !takes_translucent(registry, id)
                    })
                {
                    errors.push(ContentError::OutOfRange {
                        at: origin.at("translucent:", "translucent"),
                        expected: "`translucent` only on a block with `opaque: false` and without \
                                   `render: cutout`; a fluid says it in its `fluid`",
                    });
                }
                if entry.filled_afar
                    && (!entry.body
                        || registry.is_some_and(|registry| {
                            registry.ids().any(|id| {
                                file_name_of(registry, id) == name
                                    && !takes_filled_afar(registry, id)
                            })
                        }))
                {
                    errors.push(ContentError::OutOfRange {
                        at: origin.at("filled_afar:", "filled_afar"),
                        expected: "`filled_afar` only on a block with `render: cutout` that is a \
                                   whole cube, without `body: false`",
                    });
                }
                if let Some(registry) = registry {
                    moving::check_block(&origin, &entry, registry, errors);
                    model::check_block(&origin, &entry, registry, errors);
                    check_states(&origin, &entry, registry, errors);
                }
                check_connect(&origin, &entry, registry, tags, errors);
                entries.insert(name, entry);
            }
            Err(error) => errors.push(ContentError::Parse { file, error }),
        }
    }
    (entries, files_of)
}

/// The pack's textures by the stem of their file names, with their `.mossmeta` animations; an
/// error for each other entry, and for metadata without its image.
fn texture_set<S: AsRef<str>>(
    pack: &PackLooks<'_, S>,
    errors: &mut Vec<ContentError>,
) -> TextureSet {
    let mut textures = TextureSet::default();
    let shown = |file: &str| format!("{}/assets/textures/blocks/{file}", pack.dir);
    for file in pack.texture_files {
        let file = file.as_ref();
        match file_stem(file, "png") {
            Some(stem) => {
                textures
                    .names
                    .insert(stem.to_owned(), TextureMeta::default());
            }
            None if file_stem(file, TEXTURE_META_EXTENSION).is_some() => {}
            None => errors.push(ContentError::InvalidFileName {
                file: shown(file),
                extension: "png",
            }),
        }
    }
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    for (path, src) in pack.texture_meta_files {
        let (path, src) = (path.as_ref(), src.as_ref());
        let file = shown(path);
        let texture =
            file_stem(path, TEXTURE_META_EXTENSION).and_then(|stem| textures.names.get_mut(stem));
        let Some(texture) = texture else {
            errors.push(ContentError::OutOfRange {
                at: file,
                expected: "the PNG of the same name beside it",
            });
            continue;
        };
        match parse_ron_with::<TextureMeta>(&options, src) {
            Ok(meta) => {
                if meta.animation.is_some() && meta.tiles.is_some() {
                    errors.push(ContentError::OutOfRange {
                        at: format!("{file}: tiles"),
                        expected: "`animation` or `tiles`, not both",
                    });
                }
                if meta.tiles.as_ref().is_some_and(|tiles| !tiles.is_valid()) {
                    errors.push(ContentError::OutOfRange {
                        at: format!("{file}: tiles"),
                        expected: "1 to 256 tiles, weights adding up to 1 to 1024",
                    });
                }
                if let Some(Err(error)) = meta.animation.as_ref().map(TextureAnimation::check) {
                    errors.push(ContentError::Animation { file, error });
                }
                *texture = meta;
            }
            Err(error) => errors.push(ContentError::Parse { file, error }),
        }
    }
    textures.take_glows(shown, errors);
    textures
}
