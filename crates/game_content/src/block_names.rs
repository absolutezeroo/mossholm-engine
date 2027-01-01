//! The blocks a file names, one by one or by tag (`#pack:name`), looked for among those of the packs.

use std::collections::{BTreeMap, BTreeSet};

use crate::gauges::may_name;
use crate::pack::PackManifest;

/// The blocks of each tag, by its name.
pub(crate) type TaggedBlocks<'a> = BTreeMap<&'a str, &'a BTreeSet<String>>;

/// The type names of the blocks that `named`, a list `field` of a file of `pack`, holds: each one of the `known`
/// blocks, or the members of one of their `tags`. What is wrong with it goes in `problems`.
pub(crate) fn blocks_named(
    pack: &PackManifest,
    (field, named): (&str, &[String]),
    (known, tags): (&BTreeSet<&str>, &TaggedBlocks<'_>),
    problems: &mut Vec<String>,
) -> BTreeSet<String> {
    let before = problems.len();
    let mut blocks = BTreeSet::new();
    for name in named {
        let found = match name.strip_prefix('#') {
            Some(tag) => may_name(pack, "tag", tag).and_then(|()| {
                let tag = tags.get(tag);
                let members = tag.map(|members| blocks.extend(members.iter().cloned()));
                members.ok_or_else(|| format!("`{name}` is no tag of blocks"))
            }),
            None => may_name(pack, "block", name).and_then(|()| {
                let block = known.contains(name.as_str());
                let block = block.then(|| blocks.insert(name.clone())).map(|_| ());
                block.ok_or_else(|| format!("`{name}` is no block"))
            }),
        };
        problems.extend(found.err().map(|problem| format!("`{field}`: {problem}")));
    }
    if !named.is_empty() && blocks.is_empty() && problems.len() == before {
        problems.push(format!("`{field}` names tags that no block is in"));
    }
    blocks
}
