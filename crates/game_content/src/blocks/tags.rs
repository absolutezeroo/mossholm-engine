//! Block tags (ADR 0040): declared sets of block types that mechanics read and packs share.
//! A tag is declared by a file `tags/blocks/<stem>.ron` of its pack (id `<pack>:<stem>`); a
//! block joins it from its own file (`tags: [...]`), naming tags of its own pack or of a pack
//! it hard-depends on, so a pack only ever puts its own blocks in a tag. A tag is the union of
//! its members over the loaded packs: whatever their order, the same set. Every mistake is a
//! positioned error, never a silently empty set.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use super::BlockEntry;
use crate::{ContentError, file_stem, pack::PackManifest, parse_ron};

/// The contents of a `tags/blocks/<stem>.ron` file.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TagFile {
    /// What the set means, for modders and the content report.
    #[serde(default)]
    pub description: String,
}

/// A tag declared by a pack's file.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct TagDecl {
    /// `<pack>:<stem>`.
    pub id: String,
    /// The file, as messages name it (`content/ns/tags/blocks/tag.ron`).
    pub file: String,
    pub description: String,
}

/// A resolved block tag ([`crate::blocks::LoadedPacks::tags`]).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BlockTag {
    /// The pack that declares it, then the file's path inside the pack
    /// (`ns/tags/blocks/tag.ron`).
    pub declared_in: String,
    pub description: String,
    /// Its member block types, by name, sorted: every block of the loaded packs that joins it.
    pub members: BTreeSet<String>,
}

/// The tags some components name, each once with its members. Where a component names a tag its name
/// stays: members copied to each place would grow as the square of the packs.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct NamedTags(BTreeMap<String, BTreeSet<String>>);

impl NamedTags {
    /// Keeps the tags among `names` (`#ns:tag`); one that is not in `tags` has no member.
    pub(in crate::blocks) fn keep(&mut self, names: &[String], tags: &BTreeMap<String, BlockTag>) {
        for tag in names.iter().filter_map(|name| name.strip_prefix('#')) {
            if !self.0.contains_key(tag) {
                let members = tags.get(tag).map(|tag| tag.members.clone());
                self.0.insert(tag.to_owned(), members.unwrap_or_default());
            }
        }
    }

    /// The blocks `name` stands for: a tag's members, or itself.
    pub fn blocks<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        let (block, members) = match name.strip_prefix('#') {
            Some(tag) => (None, self.0.get(tag)),
            None => (Some(name), None),
        };
        let members = members.into_iter().flatten().map(String::as_str);
        block.into_iter().chain(members)
    }

    /// The tags, by name without the `#`.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }
}

/// Parses a pack's `tags/blocks/` files (`(path relative to tags/blocks/, contents)`, listed as
/// `blocks/` is); an error per bad file, naming it.
pub(crate) fn parse_tag_files<S: AsRef<str>>(
    pack: &PackManifest,
    pack_dir: &str,
    files: &[(S, S)],
) -> (Vec<TagDecl>, Vec<ContentError>) {
    let (mut tags, mut errors) = (Vec::new(), Vec::new());
    for (path, src) in files {
        let path = path.as_ref();
        let file = format!("{pack_dir}/tags/blocks/{path}");
        let Some(stem) = file_stem(path, "ron") else {
            errors.push(ContentError::InvalidFileName {
                file,
                extension: "ron",
            });
            continue;
        };
        match parse_ron::<TagFile>(src.as_ref()) {
            Ok(parsed) => tags.push(TagDecl {
                id: format!("{}:{stem}", pack.id),
                file,
                description: parsed.description,
            }),
            Err(error) => errors.push(ContentError::Parse { file, error }),
        }
    }
    (tags, errors)
}

/// One pack's part in the resolution: its manifest, its folder as messages show it, its
/// blocks and its declared tags.
pub(crate) struct PackTags<'a> {
    pub manifest: &'a PackManifest,
    pub dir: &'a str,
    pub blocks: &'a [BlockEntry],
    pub tags: &'a [TagDecl],
}

/// Every tag of `packs` with its members (ADR 0040), and an error for each block naming a tag
/// no loaded pack declares, a tag of a pack it does not depend on, or one tag twice.
pub(crate) fn resolve_tags(
    packs: &[PackTags<'_>],
) -> (BTreeMap<String, BlockTag>, Vec<ContentError>) {
    let mut errors = Vec::new();
    let mut tags: BTreeMap<String, BlockTag> = BTreeMap::new();
    for pack in packs {
        for decl in pack.tags {
            let inside = decl
                .file
                .strip_prefix(pack.dir)
                .and_then(|rest| rest.strip_prefix('/'))
                .unwrap_or(&decl.file);
            tags.insert(
                decl.id.clone(),
                BlockTag {
                    declared_in: format!("{}/{inside}", pack.manifest.id),
                    description: decl.description.clone(),
                    members: BTreeSet::new(),
                },
            );
        }
    }
    for pack in packs {
        let reachable: BTreeSet<&str> = std::iter::once(pack.manifest.id.as_str())
            .chain(pack.manifest.depends.iter().map(|dep| dep.id.as_str()))
            .collect();
        for block in pack.blocks {
            let mut seen = BTreeSet::new();
            for tag in &block.tags {
                if !seen.insert(tag.as_str()) {
                    errors.push(ContentError::DuplicateTag {
                        file: block.file.clone(),
                        tag: tag.clone(),
                    });
                    continue;
                }
                let namespace = tag.split_once(':').map_or("", |(namespace, _)| namespace);
                let Some(resolved) = tags.get_mut(tag) else {
                    errors.push(ContentError::UnknownTag {
                        file: block.file.clone(),
                        tag: tag.clone(),
                    });
                    continue;
                };
                if !reachable.contains(namespace) {
                    errors.push(ContentError::TagOutOfReach {
                        file: block.file.clone(),
                        tag: tag.clone(),
                        pack: pack.manifest.id.clone(),
                    });
                    continue;
                }
                resolved.members.insert(block.name.clone());
            }
        }
    }
    (tags, errors)
}

#[cfg(test)]
mod tests;
