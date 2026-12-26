//! The rules of `moving` and `body` that serde cannot check.

use game_voxel::{BlockRegistry, appearance::MAX_MOVING_PARTS};

use super::{
    MAX_EASE_MS, MAX_PART_BOXES, MAX_PART_MOTIONS, MAX_PART_REACH, MovingPart, OUT_OF_RANGE,
    PART_RANGE, carrier, farthest,
};
use crate::appearance::check::EntryAt;
use crate::appearance::files::TextureSet;
use crate::appearance::turned::file_name_of;
use crate::appearance::{AppearanceEntry, Textures};
use crate::{ContentError, parse_hex_color};

/// The rules of `moving` and `body` that serde cannot check.
pub(in crate::appearance) fn check(
    origin: &EntryAt<'_>,
    entry: &AppearanceEntry,
    textures: &TextureSet,
    errors: &mut Vec<ContentError>,
) {
    let mut wrong = |at: String, expected: &'static str| {
        errors.push(ContentError::OutOfRange { at, expected });
    };
    if entry.moving.len() > MAX_MOVING_PARTS {
        wrong(
            origin.at("moving:", "moving"),
            "at most 8 moving parts in a block",
        );
        return;
    }
    if !entry.body && entry.moving.is_empty() && entry.model.is_none() {
        wrong(
            origin.at("body:", "body"),
            "`body: false` with a `model` or a part in `moving`: nothing else would be drawn",
        );
    }
    if entry.offset.is_some() && !entry.moving.is_empty() {
        wrong(
            origin.at("offset:", "offset"),
            "no `offset` beside `moving`: a part would leave its block",
        );
    }
    for (i, part) in entry.moving.iter().enumerate() {
        let at = |field: &str| {
            let name = format!("name: \"{}\"", part.name);
            origin.at_one(&name, &format!("moving[{i}].{field}"))
        };
        check_part(&entry.moving, i, &at, errors);
        check_paint(origin, entry, part, &at, textures, errors);
    }
}

/// The rules of `parts[index]` about its places and moves; `at` says where a field of it is.
fn check_part(
    parts: &[MovingPart],
    index: usize,
    at: &dyn Fn(&str) -> String,
    errors: &mut Vec<ContentError>,
) {
    let Some(part) = parts.get(index) else {
        return;
    };
    let mut wrong = |field: &str, expected: &'static str| {
        errors.push(ContentError::OutOfRange {
            at: at(field),
            expected,
        });
    };
    let named = |byte: u8| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_');
    let before = parts.iter().take(index);
    if part.name.is_empty()
        || !part.name.bytes().all(named)
        || before.clone().any(|other| other.name == part.name)
    {
        wrong("name", "a name of `[a-z0-9_]+` no other part has");
    }
    if part.on.is_some() && carrier(parts, index).is_none() {
        wrong("on", "the name of a part written before this one");
    }
    if part.on.is_some() && !part.oriented {
        wrong("oriented", "nothing with `on`: a part goes as its carrier");
    }
    if !(1..=MAX_PART_BOXES).contains(&part.boxes.len()) {
        wrong("boxes", "1 to 8 boxes");
    }
    let mut sound = true;
    for (i, one) in part.boxes.iter().enumerate() {
        if let Some(problem) = one.problem() {
            wrong(&format!("boxes[{i}]"), problem);
            sound = false;
        }
        if one.faces.as_ref().is_some_and(Vec::is_empty) {
            wrong(&format!("boxes[{i}].faces"), "at least one face");
        }
    }
    if !part.pivot.iter().all(|at| PART_RANGE.contains(at)) {
        wrong("pivot", "from -48 to 64 sixteenths of a block");
        sound = false;
    }
    if !part.own().is_in_range() {
        wrong("turn", OUT_OF_RANGE);
        sound = false;
    }
    for (i, pose) in part.poses.iter().enumerate() {
        if pose.when.is_empty() || pose.when.values().any(|values| values.0.is_empty()) {
            wrong(
                &format!("poses[{i}].when"),
                "a condition in each entry, with a value for each property",
            );
        }
        if pose.turn.is_none() && pose.slide.is_none() && pose.scale.is_none() {
            wrong(&format!("poses[{i}]"), "a `turn`, a `slide` or a `scale`");
        }
        if !part.posed(pose).is_in_range() {
            wrong(&format!("poses[{i}]"), OUT_OF_RANGE);
            sound = false;
        }
    }
    if part.ease.ms > MAX_EASE_MS {
        wrong("ease", "an `ms` of at most 10000");
    }
    if part.motions.len() > MAX_PART_MOTIONS {
        wrong("motions", "at most 4 motions");
        sound = false;
    }
    for (i, motion) in part.motions.iter().enumerate() {
        if let Some(problem) = motion.problem() {
            wrong(&format!("motions[{i}]"), problem);
            sound = false;
        }
    }
    // A carrier out of range is told at its own line; the sum then says nothing of this part.
    let far = farthest(parts, index);
    if sound && far.is_finite() && far > MAX_PART_REACH {
        wrong(
            "boxes",
            "never farther than 8 blocks from the middle of its cell, slid, grown and carried",
        );
    }
}

/// The rules of what `part` is drawn with.
fn check_paint(
    origin: &EntryAt<'_>,
    entry: &AppearanceEntry,
    part: &MovingPart,
    at: &dyn Fn(&str) -> String,
    textures: &TextureSet,
    errors: &mut Vec<ContentError>,
) {
    for set in part.written() {
        for (_, name, _) in set.slots() {
            if !textures.contains(name) {
                let at = origin.at(&format!("\"{name}\""), "moving");
                errors.push(origin.unknown_texture(at, name));
            }
        }
    }
    // A tile is chosen by the blocks beside it, which a part leaves.
    let tiles = |set: &Textures| {
        set.slots()
            .iter()
            .any(|(_, name, _)| textures.has_tiles(name))
    };
    let own =
        part.shows_the_blocks() && (entry.drawings()).any(|look| look.all_textures().any(&tiles));
    if own || part.written().any(tiles) {
        errors.push(ContentError::OutOfRange {
            at: at("textures"),
            expected: "no texture with tiles on a moving part",
        });
    }
    for (i, one) in part.boxes.iter().enumerate() {
        let Some(tint) = &one.tint else {
            continue;
        };
        if one.shows(part).is_none() {
            errors.push(ContentError::OutOfRange {
                at: at(&format!("boxes[{i}].tint")),
                expected: "a `tint` beside `textures`: the block's own have the block's",
            });
        }
        if tint.faces.is_empty() {
            errors.push(ContentError::EmptyTable(at(&format!(
                "boxes[{i}].tint.faces"
            ))));
        }
        if parse_hex_color(&tint.color).is_none() {
            errors.push(ContentError::InvalidColor {
                at: at(&format!("boxes[{i}].tint.color")),
                value: tint.color.clone(),
            });
        }
    }
}

/// The rules of `moving` and `body` against the block they are the look of.
pub(in crate::appearance) fn check_block(
    origin: &EntryAt<'_>,
    entry: &AppearanceEntry,
    registry: &BlockRegistry,
    errors: &mut Vec<ContentError>,
) {
    let states = || {
        registry
            .ids()
            .filter(|&id| file_name_of(registry, id) == origin.block)
    };
    if !entry.moving.is_empty() && states().any(|id| registry.fluid(id).is_some()) {
        errors.push(ContentError::OutOfRange {
            at: origin.at("moving:", "moving"),
            expected: "no moving part on a fluid",
        });
    }
    if !entry.body && states().any(|id| registry.occluded_faces(id) != 0) {
        errors.push(ContentError::OutOfRange {
            at: origin.at("body:", "body"),
            expected: "`body: false` only on a block that hides none of its neighbours' faces \
                       (`opaque: false`)",
        });
    }
}
