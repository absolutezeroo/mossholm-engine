//! The rules of a pack's block files that serde cannot check, every error collected.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::{MAX_BLOCK_NAME_LEN, is_valid_name};

use super::components::{self, Component};
use super::{BlockEntry, Render};
use crate::{ContentError, PackManifest};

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
    // once, and all lists together at most one name per block of the pack (the snapshot's
    // bound is one per id, and a pack has at least one id per block: what loads here always
    // makes a snapshot clients accept).
    let mut on_left = blocks.len();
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
                        "`on` names `{name}`, which is no block of the pack"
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
            if let Some(left) = on_left.checked_sub(on.len()) {
                on_left = left;
            } else {
                on_left = 0;
                errors.push(ContentError::Component {
                    file: block.file.clone(),
                    line: placed.line,
                    col: placed.col,
                    at: "requires_support".to_owned(),
                    message: format!(
                        "the `on` lists of the pack name more blocks in all than the pack has \
                         ({}): name fewer",
                        blocks.len()
                    ),
                });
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
