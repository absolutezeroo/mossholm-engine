//! The rules of a pack's block files that serde cannot check, every error collected.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::{MAX_BLOCK_NAME_LEN, is_valid_name};

use super::components::{self, Component};
use super::{BlockEntry, Render};
use crate::{ContentError, PackManifest};

/// The `on` lists of `blocks`, every loaded pack's in id order, against what a client accepts of
/// a snapshot (`snapshot/decode.rs`): a list names at most as many blocks as there are block
/// types, and all lists together at most one per block id. The first list past a bound, `None`
/// when all fit. Judged over the set and not per pack: a small pack of plants may name more
/// blocks than it has.
pub(super) fn too_many_named<'a>(
    blocks: impl Iterator<Item = &'a BlockEntry>,
    types: usize,
    ids: usize,
) -> Option<ContentError> {
    let mut left = ids;
    for block in blocks {
        for placed in &block.components {
            let Component::RequiresSupport { on, .. } = &placed.component else {
                continue;
            };
            let after = left.checked_sub(on.len()).filter(|_| on.len() <= types);
            if let Some(after) = after {
                left = after;
                continue;
            }
            return Some(ContentError::Component {
                file: block.file.clone(),
                line: placed.line,
                col: placed.col,
                at: "requires_support".to_owned(),
                message: format!(
                    "the `on` lists name more blocks in all than the loaded packs have block \
                     states ({ids}): name a tag instead"
                ),
            });
        }
    }
    None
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
        if block.name.len() > MAX_BLOCK_NAME_LEN {
            errors.push(ContentError::NameTooLong {
                name: block.name.clone(),
                len: block.name.len(),
            });
        }
        if !seen.insert(block.name.as_str()) {
            errors.push(ContentError::Duplicate(block.name.clone()));
        }
        if block.render == Render::Cutout && block.opaque {
            errors.push(ContentError::OpaqueCutout(block.name.clone()));
        }
        errors.extend(components::check(pack, block));
    }
    // The blocks a `requires_support` names in `on` (step B3-5a): blocks of the pack, each
    // once. How many all lists may name is judged once every pack is read (`too_many_named`).
    for block in blocks {
        for placed in &block.components {
            let Component::RequiresSupport { on, .. } = &placed.component else {
                continue;
            };
            for (index, name) in on.iter().enumerate() {
                // `#ns:tag` (ADR 0040) is checked by the pack set's loader.
                let problem = if name.starts_with('#') {
                    if name.len() > MAX_BLOCK_NAME_LEN {
                        Some(format!(
                            "`on` names a tag of {} bytes, past the {MAX_BLOCK_NAME_LEN} a name may have",
                            name.len()
                        ))
                    } else {
                        on.get(..index)
                            .is_some_and(|before| before.contains(name))
                            .then(|| format!("`on` names `{name}` twice"))
                    }
                } else if !seen.contains(name.as_str()) {
                    Some(format!(
                        "`on` names `{name}`, which is no block of the pack (another pack's \
                         blocks are named by a tag: `#pack:tag`)"
                    ))
                } else if on.get(..index).is_some_and(|before| before.contains(name)) {
                    Some(format!("`on` names `{name}` twice"))
                } else {
                    None
                };
                if let Some(message) = problem {
                    errors.push(ContentError::Component {
                        file: block.file.clone(),
                        line: placed.line,
                        col: placed.col,
                        at: "requires_support".to_owned(),
                        message,
                    });
                }
            }
        }
    }
    // The blocks a `collapse` owns (ADR 0045): blocks of the pack, each once, never a member
    // (a member falls by its links; owned, it would also go by stamps, twice).
    let members: BTreeSet<&str> = blocks
        .iter()
        .filter(|block| {
            block
                .components
                .iter()
                .any(|placed| matches!(placed.component, Component::Collapse { .. }))
        })
        .map(|block| block.name.as_str())
        .collect();
    for block in blocks {
        for placed in &block.components {
            let Component::Collapse {
                owns: Some(owns), ..
            } = &placed.component
            else {
                continue;
            };
            for (index, name) in owns.blocks.iter().enumerate() {
                let problem = if !seen.contains(name.as_str()) {
                    Some(format!(
                        "`owns` names `{name}`, which is no block of the pack"
                    ))
                } else if members.contains(name.as_str()) {
                    Some(format!(
                        "`owns` names `{name}`, a member of a structure: members fall by their links"
                    ))
                } else if owns
                    .blocks
                    .get(..index)
                    .is_some_and(|before| before.contains(name))
                {
                    Some(format!("`owns` names `{name}` twice"))
                } else {
                    None
                };
                if let Some(message) = problem {
                    errors.push(ContentError::Component {
                        file: block.file.clone(),
                        line: placed.line,
                        col: placed.col,
                        at: "collapse".to_owned(),
                        message,
                    });
                }
            }
        }
    }
    errors.extend(components::fall_name_problems(blocks));
    // Block aliases (step B1-4): valid names, never a defined block, claimed once.
    let mut claimed: BTreeMap<&str, &str> = BTreeMap::new();
    for block in blocks {
        for alias in &block.aliases {
            let problem = if !is_valid_name(alias) {
                Some("not a `namespace:path` name")
            } else if seen.contains(alias.as_str()) {
                Some("a block of the pack has this name")
            } else if claimed.insert(alias, &block.name).is_some() {
                Some("another block claims it too")
            } else {
                None
            };
            if let Some(reason) = problem {
                errors.push(ContentError::InvalidAlias {
                    block: block.name.clone(),
                    alias: alias.clone(),
                    reason,
                });
            }
        }
    }
    errors
}
