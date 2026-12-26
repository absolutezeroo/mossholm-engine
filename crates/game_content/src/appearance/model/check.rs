//! The rules of `model` and `until` that serde cannot check.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::{BlockRegistry, Face, registry::ways_along};

use super::{
    ElementFace, MAX_CROSS_PLANES, MAX_MODEL_ELEMENTS, MAX_MODEL_UNTIL, Model, ModelElement,
};
use crate::ContentError;
use crate::appearance::check::EntryAt;
use crate::appearance::files::TextureSet;
use crate::appearance::turned::{file_name_of, state_values};
use crate::appearance::{AppearanceEntry, FaceName, Textures};

pub(in crate::appearance) fn check(
    origin: &EntryAt<'_>,
    entry: &AppearanceEntry,
    textures: &TextureSet,
    errors: &mut Vec<ContentError>,
) {
    let mut wrong = |needle: &str, field: &str, expected: &'static str| {
        errors.push(ContentError::OutOfRange {
            at: origin.at(needle, field),
            expected,
        });
    };
    if let Some(until) = entry.until {
        if entry.model.is_none() {
            wrong(
                "until:",
                "until",
                "`until` beside a `model`: the rest is always drawn",
            );
        }
        if !(1..=MAX_MODEL_UNTIL).contains(&until) {
            wrong("until:", "until", "1 to 64 chunks");
        }
    }
    let Some(model) = &entry.model else {
        return;
    };
    if entry.drawings().any(|look| look.translucent) {
        wrong(
            "model:",
            "model",
            "no `model` on a `translucent` look: it is drawn with holes, never blended",
        );
    }
    match model {
        &Model::Cross {
            planes,
            width,
            height,
        } => {
            // Never true of a NaN.
            if !(1..=MAX_CROSS_PLANES).contains(&planes)
                || !(1.0..=32.0).contains(&width)
                || !(1.0..=24.0).contains(&height)
            {
                wrong(
                    "model:",
                    "model",
                    "a cross of 1 to 4 `planes`, 1 to 32 sixteenths in `width` and 1 to 24 in \
                     `height`",
                );
            }
        }
        Model::Elements(elements) => {
            if !(1..=MAX_MODEL_ELEMENTS).contains(&elements.len()) {
                wrong("model:", "model", "1 to 32 elements");
            }
            for (i, element) in elements.iter().enumerate() {
                let mut wrong = |field: &str, expected| {
                    wrong("model:", &format!("model[{i}]{field}"), expected);
                };
                if element.when.values().any(|values| values.0.is_empty()) {
                    wrong(".when", "a value for each property");
                }
                if element.linked.iter().any(BTreeMap::is_empty) {
                    wrong(".linked", "each names a side");
                }
                check_element(entry, element, &mut wrong);
            }
        }
    }
    for name in model.written() {
        if !textures.contains(name) {
            let at = origin.at(&format!("\"{name}\""), "model");
            errors.push(origin.unknown_texture(at, name));
        }
    }
    // A tile is chosen by the blocks beside it, whose faces a model's do not meet.
    let tiles = |set: &Textures| {
        set.slots()
            .iter()
            .any(|(_, name, _)| textures.has_tiles(name))
    };
    let own =
        model.shows_the_blocks() && (entry.drawings()).any(|look| look.all_textures().any(tiles));
    if own || model.written().any(|name| textures.has_tiles(name)) {
        errors.push(ContentError::OutOfRange {
            at: origin.at("model:", "model"),
            expected: "no texture with tiles in a model",
        });
    }
}

fn check_element(
    entry: &AppearanceEntry,
    element: &ModelElement,
    wrong: &mut dyn FnMut(&str, &'static str),
) {
    if let Some(problem) = element.problem() {
        wrong("", problem);
        return;
    }
    let faces = element.faces.iter().flat_map(BTreeMap::iter);
    let faces: Vec<(&FaceName, &ElementFace)> = faces.collect();
    if element.faces.is_some() && faces.is_empty() {
        wrong(".faces", "at least one face");
    }
    if faces.iter().any(|&(&name, _)| !element.has_area(name)) {
        wrong(
            ".faces",
            "of a flat element, only the two faces across it: the others are lines",
        );
    } else if element.both_sides && element.flat().is_some() && faces.len() > 1 {
        wrong(
            ".both_sides",
            "one face in `faces`: seen from both sides, two at one place would hide each other",
        );
    }
    let tinted = entry.drawings().any(|look| look.extras.tint.is_some());
    for (_, face) in faces {
        if let Some([left, top, right, bottom]) = face.uv {
            // Never true of a NaN.
            let inside = [left, top, right, bottom]
                .iter()
                .all(|at| (0.0..=16.0).contains(at));
            if !inside || left == right || top == bottom {
                wrong(
                    ".uv",
                    "left, top, right and bottom from 0 to 16 sixteenths of the image, no side \
                     of no length",
                );
            }
        }
        if face.tinted == Some(true) && !tinted {
            wrong(".tinted", "a `tint` of the block, whose colour it takes");
        }
    }
}

/// The rules of `model` against the block it is the look of.
pub(in crate::appearance) fn check_block(
    origin: &EntryAt<'_>,
    entry: &AppearanceEntry,
    registry: &BlockRegistry,
    errors: &mut Vec<ContentError>,
) {
    let fluid = |id| file_name_of(registry, id) == origin.block && registry.fluid(id).is_some();
    if entry.model.is_some() && registry.ids().any(fluid) {
        errors.push(ContentError::OutOfRange {
            at: origin.at("model:", "model"),
            expected: "no `model` on a fluid",
        });
    }
    let Some(Model::Elements(elements)) = &entry.model else {
        return;
    };
    if elements.iter().all(|element| element.linked.is_empty()) {
        return;
    }
    let named = elements.iter().flat_map(|element| &element.linked);
    let named: BTreeSet<Face> = named
        .flat_map(BTreeMap::keys)
        .map(|name| name.face())
        .collect();
    // A turn finer than a quarter would leave its sides between those of the cell.
    let turns = entry.offset.as_ref().is_some_and(|offset| offset.rotate);
    let points = |id| {
        let block = registry.block_type(id);
        let signal = block.and_then(|block| registry.type_signal(block));
        let values = state_values(registry, id);
        let turn = crate::blocks::turn_of(&values);
        let ways = ways_along(registry.signal_table().surface(id));
        signal.is_some_and(|signal| signal.points)
            && crate::blocks::fine_turn_of(&values) == 0
            && named.iter().all(|&side| ways.contains(&turn.face(side)))
    };
    let mut own = registry
        .ids()
        .filter(|&id| file_name_of(registry, id) == origin.block);
    if turns || !own.all(points) {
        errors.push(ContentError::OutOfRange {
            at: origin.at("linked:", "model"),
            expected: "`linked` on a block whose `signal` `points`, which nothing turns by less than a \
                       quarter turn, each naming some of the four sides around the one it `lies` on \
                       (`front`, `back`, `left` and `right`, on the ground)",
        });
    }
}
