//! The rocks under the land (`geology`): two fields of the place choose a province as the climate chooses a
//! biome, and a province is a pile of layers by height, lifted by a fold. It says which block stands
//! where the one `default_block` does; what is written over that stays. It reads the place alone, so
//! whatever comes after may read it: a field by `province(..)`, the ground by the rock it stands on.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::{BlockRegistry, WORLD_MAX_Y, WORLD_MIN_Y, registry::is_valid_name};
use serde::Deserialize;

use super::FieldGraph;
use super::validate::{check_field, check_land_block};
use crate::ContentError;

/// In the place of a block's name, where the ground is made of something (`top`, `filler`, `layers`, a shore): the
/// rock of the place. In a list of `ground`: any of them.
pub const ROCK: &str = "rock";
/// Provinces at most.
pub const MAX_PROVINCES: usize = 16;
/// Layers of a province at most: each border of two costs every chunk it crosses.
pub const MAX_ROCK_LAYERS: usize = 8;
/// Rocks that say what veins become in them, at most, and blocks of veins in one.
pub const MAX_ROCKS: usize = 64;
/// How far a fold may lift the layers or let them down, in blocks.
pub const MAX_FOLD: f32 = 64.0;
/// Noise octaves behind the axes and the fold, at most: every chunk column asks them.
const MAX_ROCK_OCTAVES: u32 = 16;
const _: () = assert!(
    MAX_PROVINCES == 16
        && MAX_ROCK_LAYERS == 8
        && MAX_ROCKS == 64
        && MAX_FOLD == 64.0
        && MAX_ROCK_OCTAVES == 16
);

/// `geology: Some((axes: .., provinces: [..]))`; left out, the one `default_block` everywhere.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GeologySettings {
    /// Two fields of the place alone, neither of a biome nor of a course: of the provinces, the nearest to what
    /// they are worth there is taken. They are read each 16 blocks, straight between.
    pub axes: (String, String),
    /// A field of the same kind, in blocks, -64 to 64: how far the layers are lifted there. Left out, they lie
    /// level.
    #[serde(default)]
    pub fold: Option<String>,
    /// What veins become in the rocks that are not the `default_block`.
    #[serde(default)]
    pub rocks: Vec<RockSettings>,
    /// At least one. Where two boxes overlap, the first listed has it.
    pub provinces: Vec<ProvinceSettings>,
}

/// A rock, and the veins in it. A vein that says not where it goes (`into`) goes round a rock that is written here and
/// says nothing of its block; in one that is not written here it lays its own block.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RockSettings {
    /// The rock, by name.
    pub block: String,
    /// By the block a vein is made of, the one it lays in this rock.
    #[serde(default)]
    pub veins: BTreeMap<String, String>,
}

/// A country of rocks.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProvinceSettings {
    /// `namespace:name`, unique: what fields, caves and other packs call it by.
    pub name: String,
    /// The middle of its box, by the two axes.
    pub at: (f32, f32),
    /// The half widths of the box, 0 to 2; a point where left out.
    #[serde(default)]
    pub spread: (f32, f32),
    /// Its rocks, from the top down, 1 to 8.
    pub layers: Vec<RockLayer>,
}

/// One rock of a province.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RockLayer {
    /// By name.
    pub block: String,
    /// The lowest height it is at, where nothing folds it. The last layer has none: it is all that is under.
    #[serde(default)]
    pub from: Option<i32>,
}

impl ProvinceSettings {
    /// The middle and the half widths of its box.
    #[must_use]
    pub fn in_axes(&self) -> ([f32; 2], [f32; 2]) {
        (self.at.into(), self.spread.into())
    }
}

/// Pushes every violation of the geology; `graph` is the settings' own, `None` when it is refused (its
/// errors are already listed).
pub(super) fn validate(
    geology: &GeologySettings,
    graph: Option<&FieldGraph>,
    registry: &BlockRegistry,
    errors: &mut Vec<ContentError>,
) {
    let refuse = |errors: &mut Vec<ContentError>, at: &str, expected: &'static str| {
        let at = format!("geology.{at}");
        errors.push(ContentError::OutOfRange { at, expected });
    };
    if !(1..=MAX_PROVINCES).contains(&geology.provinces.len()) {
        refuse(errors, "provinces", "1 to 16 provinces");
    }
    if geology.rocks.len() > MAX_ROCKS {
        refuse(errors, "rocks", "at most 64 rocks");
    }
    let mut names = BTreeSet::new();
    for (i, province) in geology.provinces.iter().enumerate() {
        let at = format!("provinces[{i}]");
        let named = || (format!("geology.{at}.name"), province.name.clone());
        if !is_valid_name(&province.name) {
            let (at, name) = named();
            errors.push(ContentError::InvalidId { at, name });
        } else if !names.insert(province.name.as_str()) {
            let (at, name) = named();
            errors.push(ContentError::DuplicateId { at, name });
        }
        let (middle, half) = province.in_axes();
        // Written so that a number that is none is refused.
        if !middle.iter().all(|at| (-4.0..=4.0).contains(at)) {
            refuse(errors, &format!("{at}.at"), "two numbers from -4 to 4");
        }
        if !half.iter().all(|half| (0.0..=2.0).contains(half)) {
            refuse(errors, &format!("{at}.spread"), "half widths from 0 to 2");
        }
        check_layers(&province.layers, &at, registry, errors);
    }
    let mut known = BTreeSet::new();
    for (i, rock) in geology.rocks.iter().enumerate() {
        let at = format!("geology.rocks[{i}]");
        if !known.insert(rock.block.as_str()) {
            let (at, name) = (format!("{at}.block"), rock.block.clone());
            errors.push(ContentError::DuplicateId { at, name });
        }
        check_land_block(errors, format!("{at}.block"), &rock.block, registry);
        if rock.veins.len() > MAX_ROCKS {
            refuse(errors, &format!("rocks[{i}].veins"), "at most 64 blocks");
        }
        for (vein, here) in &rock.veins {
            check_land_block(errors, format!("{at}.veins"), vein, registry);
            check_land_block(errors, format!("{at}.veins.\"{vein}\""), here, registry);
        }
    }
    if let Some(graph) = graph {
        check_fields(geology, graph, errors);
    }
}

fn check_layers(
    layers: &[RockLayer],
    at: &str,
    registry: &BlockRegistry,
    errors: &mut Vec<ContentError>,
) {
    let at = format!("geology.{at}.layers");
    for (i, layer) in layers.iter().enumerate() {
        check_land_block(errors, format!("{at}[{i}].block"), &layer.block, registry);
    }
    let mut refuse = |expected: &'static str| {
        let at = at.clone();
        errors.push(ContentError::OutOfRange { at, expected });
    };
    if !(1..=MAX_ROCK_LAYERS).contains(&layers.len()) {
        refuse("1 to 8 layers");
        return;
    }
    let Some((last, above)) = layers.split_last() else {
        return;
    };
    let heights = WORLD_MIN_Y..WORLD_MAX_Y;
    let froms: Option<Vec<i32>> = above.iter().map(|layer| layer.from).collect();
    let goes_down = froms.is_some_and(|froms| {
        froms.iter().all(|from| heights.contains(from)) && froms.windows(2).all(|w| w[0] > w[1])
    });
    if last.from.is_some() || !goes_down {
        refuse("a `from` in each layer but the last, heights of the world that go down");
    }
}

/// The fields a province is chosen by, and the fold.
fn check_fields(geology: &GeologySettings, graph: &FieldGraph, errors: &mut Vec<ContentError>) {
    let mut read = Vec::new();
    let axes = [("axes.0", &geology.axes.0), ("axes.1", &geology.axes.1)];
    let fold = geology.fold.iter().map(|fold| ("fold", fold));
    for (what, field) in axes.into_iter().chain(fold) {
        let at = format!("geology.{what}");
        let Some(node) = check_field(errors, at.clone(), field, graph) else {
            continue;
        };
        read.push(node);
        let bounds = graph.bounds(node).unwrap_or_default();
        let expected = if graph.rank(node) > 0 {
            "a field of the place alone: no `biome` nor `course` behind it"
        } else if what == "fold" && !(-MAX_FOLD <= bounds.0 && bounds.1 <= MAX_FOLD) {
            "a field that stays between -64 and 64 blocks"
        } else {
            continue;
        };
        errors.push(ContentError::OutOfRange { at, expected });
    }
    if graph.octaves_behind(&read) > MAX_ROCK_OCTAVES {
        errors.push(ContentError::OutOfRange {
            at: "geology".into(),
            expected: "at most 16 noise octaves behind its fields",
        });
    }
}

#[cfg(test)]
mod tests;
