//! Surface rules (`docs/specs/worldgen.md` step M3): which blocks cover a column, asked before its
//! biome and the shore. A rule applies where every condition it writes holds; of those that
//! apply, the highest priority wins, then the first name, so the packs' load order has no part
//! in it.

use std::collections::BTreeSet;

use game_voxel::{BlockRegistry, WORLD_MAX_Y, WORLD_MIN_Y};
use serde::Deserialize;

use super::fields::{FieldGraph, MAX_FIELD_OCTAVES};
use super::{BiomeSettings, GroundLayer};
use crate::ContentError;
use game_voxel::registry::is_valid_name;

/// Surface rules of every pack together.
pub const MAX_SURFACE_RULES: usize = 64;

/// What covers the columns some conditions select. A condition left out always holds.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurfaceRule {
    /// `namespace:name`, unique: of two rules of one priority, the first name wins.
    pub name: String,
    /// -1000 to 1000; the highest rule that applies wins.
    #[serde(default)]
    pub priority: i32,
    /// The biomes it covers, by name or by tag (`"#ns:tag"`); every one when empty.
    #[serde(default)]
    pub biomes: Vec<String>,
    /// Lowest and highest top block of the column.
    #[serde(default)]
    pub height: Option<(i32, i32)>,
    /// A field, in blocks, added to the column's height before `height` is asked: an altitude
    /// line that wavers.
    #[serde(default)]
    pub offset: Option<String>,
    /// Lowest and highest rise of the land, in blocks per block (1 is a 45° slope), without its
    /// overhangs.
    #[serde(default)]
    pub slope: Option<(f32, f32)>,
    /// Nearest and farthest distance to the edge of a course, in blocks, negative in its bed:
    /// `(-32, 0)` covers the beds, `(0, 3)` the banks. A course is felt as far as its `blend`.
    #[serde(default)]
    pub course: Option<(f32, f32)>,
    /// A field: only where it is above 0.
    #[serde(default, rename = "where")]
    pub mask: Option<String>,
    /// The solid block right under air.
    pub top: String,
    /// The solid blocks under it; the ones the biome or the shore gives when left out.
    #[serde(default)]
    pub filler: Option<String>,
    /// What lies under the top block, from the top down, in place of a `filler` and of its depth: after it comes
    /// the file's `default_block`. At most 8 layers and 31 blocks. Left out with the filler: what the biome or
    /// the shore has there.
    #[serde(default)]
    pub layers: Vec<GroundLayer>,
}

/// The rules in the order they are asked: the first that applies wins.
#[must_use]
pub fn surface_order(rules: &[SurfaceRule]) -> Vec<&SurfaceRule> {
    let mut order: Vec<&SurfaceRule> = rules.iter().collect();
    order.sort_by(|a, b| {
        b.priority
            .cmp(&a.priority)
            .then_with(|| a.name.cmp(&b.name))
    });
    order
}

/// Pushes every violation of the rules; `graph` is the settings' own, `None` when it is refused
/// (its errors are already listed).
pub(super) fn validate(
    rules: &[SurfaceRule],
    biomes: &[BiomeSettings],
    graph: Option<&FieldGraph>,
    registry: &BlockRegistry,
    errors: &mut Vec<ContentError>,
) {
    if rules.len() > MAX_SURFACE_RULES {
        errors.push(ContentError::OutOfRange {
            at: "surface".into(),
            expected: "at most 64 rules",
        });
        return;
    }
    let mut names = BTreeSet::new();
    let mut octaves = 0;
    for (i, rule) in rules.iter().enumerate() {
        let at = |what: &str| format!("surface[{i}].{what}");
        if !is_valid_name(&rule.name) {
            errors.push(ContentError::InvalidId {
                at: at("name"),
                name: rule.name.clone(),
            });
        } else if !names.insert(rule.name.as_str()) {
            errors.push(ContentError::DuplicateId {
                at: at("name"),
                name: rule.name.clone(),
            });
        }
        let mut refuse = |what: &str, expected: &'static str| {
            errors.push(ContentError::OutOfRange {
                at: at(what),
                expected,
            });
        };
        if !(-1000..=1000).contains(&rule.priority) {
            refuse("priority", "-1000 to 1000");
        }
        if let Some((low, high)) = rule.height
            && !(WORLD_MIN_Y <= low && low <= high && high < WORLD_MAX_Y)
        {
            refuse("height", "two heights of the world, the lowest first");
        }
        if rule.offset.is_some() && rule.height.is_none() {
            refuse("offset", "a `height` to move");
        }
        // Written so that a number that is none is refused.
        if let Some((low, high)) = rule.slope
            && !(0.0 <= low && low <= high && high <= 1024.0)
        {
            refuse("slope", "two rises from 0 to 1024, the lowest first");
        }
        if let Some((near, far)) = rule.course
            && !(-32.0 <= near && near <= far && far <= 64.0)
        {
            refuse("course", "two distances from -32 to 64, the lowest first");
        }
        for (j, name) in rule.biomes.iter().enumerate() {
            if !biomes.iter().any(|biome| biome.is_named(name)) {
                errors.push(ContentError::UnknownName {
                    at: at(&format!("biomes[{j}]")),
                    kind: "biome",
                    name: name.clone(),
                });
            }
        }
        for (what, field) in [("offset", &rule.offset), ("where", &rule.mask)] {
            let (Some(field), Some(graph)) = (field, graph) else {
                continue;
            };
            match graph.field(field) {
                Some(node) => octaves += graph.octaves_behind(&[node]),
                None => errors.push(ContentError::UnknownName {
                    at: at(what),
                    kind: "field",
                    name: field.clone(),
                }),
            }
        }
        let before = errors.len();
        let blocks = [("top", Some(&rule.top)), ("filler", rule.filler.as_ref())];
        for (what, block) in blocks {
            if let Some(block) = block {
                super::check_block(errors, at(what), block, registry);
            }
        }
        // The land's blocks too; one refused above is not reported twice.
        if errors.len() == before {
            for (what, block) in blocks {
                if let Some(block) = block {
                    super::check_ground(errors, at(what), block, registry);
                }
            }
        }
        super::check_layers(errors, &at("layers"), &rule.layers, registry);
        if rule.filler.is_some() && !rule.layers.is_empty() {
            errors.push(ContentError::OutOfRange {
                at: at("layers"),
                expected: "one of `filler` and `layers`",
            });
        }
    }
    // Each rule asks its own fields: counted for each.
    if octaves > MAX_FIELD_OCTAVES {
        errors.push(ContentError::OutOfRange {
            at: "surface".into(),
            expected: "at most 48 noise octaves in all behind the rules' fields",
        });
    }
}

#[cfg(test)]
mod tests;
