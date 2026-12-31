//! The `places` section of an item file (ADR 0023): the block it puts down, and what the item asks for that,
//! whatever the block asks for itself. Both sides read it: the client aims and predicts with it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ops::RangeInclusive;

use game_voxel::SUB_BLOCK_UNITS;
use serde::de::value::MapAccessDeserializer;
use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};

use super::MAX_STACK;
use crate::bodies::units::blocks;
use crate::gauges::may_name;
use crate::pack::PackManifest;

/// How far from the eyes an item may place, in 1/4096 of a block.
pub const PLACES_WITHIN: RangeInclusive<i32> = SUB_BLOCK_UNITS..=8 * SUB_BLOCK_UNITS;
/// The most names an `on` lists.
pub const MAX_PLACED_ON: usize = 64;

/// The blocks of each tag, by its name.
pub(crate) type TaggedBlocks<'a> = BTreeMap<&'a str, &'a BTreeSet<String>>;

/// What an item asks to place its block. An item that asks for anything places it from the hand alone.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Placing {
    /// How many of the item one block takes, all of the stack in the hand.
    pub consumes: u16,
    /// How far from the eyes it places, in 1/4096 of a block; `None`: as far as its player reaches.
    pub range: Option<i32>,
    /// The blocks it goes on, by type name, sorted; none: any.
    pub on: Vec<String>,
}

impl Placing {
    /// What an item that says nothing asks.
    pub const PLAIN: Self = Self {
        consumes: 1,
        range: None,
        on: Vec::new(),
    };

    /// Whether it asks for nothing more than one item.
    #[must_use]
    pub fn is_plain(&self) -> bool {
        *self == Self::PLAIN
    }

    pub(super) fn problem(&self) -> Option<String> {
        if !(1..=MAX_STACK).contains(&self.consumes) {
            let consumes = self.consumes;
            return Some(format!("`consumes: {consumes}`, expected 1 to {MAX_STACK}"));
        }
        if let Some(range) = self.range
            && !PLACES_WITHIN.contains(&range)
        {
            let (least, most) = PLACES_WITHIN.into_inner();
            let blocks = |units: i32| f64::from(units) / f64::from(SUB_BLOCK_UNITS);
            let (range, least, most) = (blocks(range), blocks(least), blocks(most));
            return Some(format!("`range: {range}`, expected {least} to {most}"));
        }
        let sorted = self.on.is_sorted_by(|one, next| one < next);
        (!sorted).then(|| "`on`: the names are not in order".to_owned())
    }
}

impl Default for Placing {
    fn default() -> Self {
        Self::PLAIN
    }
}

/// ```ron
/// // content/mymod/items/sprout.ron: two of them, on the ground alone
/// (places: (block: "mymod:shoot", consumes: 2, on: ["#mymod:ground"]))
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlacesRules {
    /// The block it places, by full name.
    pub block: String,
    /// How many of the item one block takes, 1 to 999, all of the stack in hand; 1 without. What the block gives
    /// back when it goes is its own `drops`, one by itself.
    #[serde(default)]
    pub consumes: Option<u16>,
    /// How far from the eyes it is placed, in blocks, 1 to 8, in place of what its player reaches; what a status adds
    /// to that is added.
    #[serde(default, deserialize_with = "blocks")]
    pub range: Option<i32>,
    /// The blocks it may be placed against, `pack:name` or `#pack:name` for those of a tag, 1 to 64; any without this.
    /// Judged once, as it is placed: what the block needs to stay there is its own `requires_support`.
    #[serde(default)]
    pub on: Option<Vec<String>>,
}

/// The `places` of an item file: the block's name alone, or a [`PlacesRules`].
pub(super) struct PlacesSection(pub PlacesRules);

impl<'de> Deserialize<'de> for PlacesSection {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct NameOrRules;

        impl<'de> Visitor<'de> for NameOrRules {
            type Value = PlacesSection;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a block's name, or `(block: \"pack:name\", ..)`")
            }

            fn visit_str<E: de::Error>(self, name: &str) -> Result<PlacesSection, E> {
                Ok(PlacesSection(PlacesRules {
                    block: name.to_owned(),
                    consumes: None,
                    range: None,
                    on: None,
                }))
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<PlacesSection, A::Error> {
                PlacesRules::deserialize(MapAccessDeserializer::new(map)).map(PlacesSection)
            }
        }

        deserializer.deserialize_any(NameOrRules)
    }
}

impl PlacesRules {
    /// What it asks once its `on`, of `pack`, is looked for among the `known` blocks and those of each of their `tags`;
    /// what is wrong with that goes in `problems`.
    pub(super) fn placing(
        &self,
        pack: &PackManifest,
        (known, tags): (&BTreeSet<&str>, &TaggedBlocks<'_>),
        problems: &mut Vec<String>,
    ) -> Placing {
        let named = self.on.as_deref().unwrap_or_default();
        if self.on.is_some() && !(1..=MAX_PLACED_ON).contains(&named.len()) {
            problems.push(format!("`on` takes 1 to {MAX_PLACED_ON} names"));
        }
        let mut on = BTreeSet::new();
        for name in named.iter().take(MAX_PLACED_ON) {
            let found = match name.strip_prefix('#') {
                Some(tag) => may_name(pack, "tag", tag).and_then(|()| {
                    let tag = tags.get(tag);
                    let members = tag.map(|members| on.extend(members.iter().cloned()));
                    members.ok_or_else(|| format!("`{name}` is no tag of blocks"))
                }),
                None => may_name(pack, "block", name).and_then(|()| {
                    let block = known.contains(name.as_str());
                    let block = block.then(|| on.insert(name.clone())).map(|_| ());
                    block.ok_or_else(|| format!("`{name}` is no block"))
                }),
            };
            problems.extend(found.err().map(|problem| format!("`on`: {problem}")));
        }
        if self.on.is_some() && on.is_empty() && problems.is_empty() {
            problems.push("`on` names tags that no block is in".to_owned());
        }
        Placing {
            consumes: self.consumes.unwrap_or(1),
            range: self.range,
            on: on.into_iter().collect(),
        }
    }
}
