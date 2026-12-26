//! The rules of an appearance file that serde cannot check, each error with its file, line and
//! field.

use std::collections::BTreeMap;

use game_voxel::BlockRegistry;

use super::entry::{AppearanceEntry, Connect, ConnectWith, MAX_FLUID_FOG_DISTANCE, OffsetEntry};
use super::files::TextureSet;
use super::{model, moving, states};
use crate::sounds::SoundsOfBlock;
use crate::texture_meta::MAX_ANIMATION_SPEED;
use crate::{
    ContentError,
    blocks::{BlockTag, Condition},
    line_of, parse_hex_color,
};

/// Every block the entry's `connect` names is in the registry, when there is one, and every tag
/// among `tags`.
pub(super) fn check_connect(
    origin: &EntryAt<'_>,
    entry: &AppearanceEntry,
    registry: Option<&BlockRegistry>,
    tags: &BTreeMap<String, BlockTag>,
    errors: &mut Vec<ContentError>,
) {
    let at = |name: &str| origin.at(&format!("\"{name}\""), "connect.with");
    match entry.connect.as_ref().map(|connect| &connect.with) {
        Some(ConnectWith::Blocks(names)) => {
            let absent =
                |name: &&String| registry.is_some_and(|registry| registry.type_of(name).is_none());
            for name in names.iter().filter(absent) {
                errors.push(ContentError::UnknownBlock {
                    at: at(name),
                    name: name.clone(),
                });
            }
        }
        Some(ConnectWith::Tag(tag)) if !tags.contains_key(tag) => {
            errors.push(ContentError::UnknownTag {
                file: at(tag),
                tag: tag.clone(),
            });
        }
        _ => {}
    }
}

/// Every condition of the entry's `states`, `animation`, `glow`, `moving`, `model`, `particles` and `sounds` names a
/// property of the block and values it has.
pub(super) fn check_states(
    origin: &EntryAt<'_>,
    entry: &AppearanceEntry,
    registry: &BlockRegistry,
    errors: &mut Vec<ContentError>,
) {
    let properties = registry
        .type_of(origin.block)
        .map_or(&[][..], |block| registry.properties(block));
    let drawn = entry.states.iter().map(|state| &state.when);
    let animated = entry.animation.iter().flat_map(|animation| {
        let states = animation.states.iter();
        states.map(|state| &state.when)
    });
    let glowing = entry.glow.iter().flat_map(|glow| {
        let states = glow.states.iter();
        states.map(|state| &state.when)
    });
    let moving = entry.moving.iter().enumerate().flat_map(|(i, part)| {
        let conditions = part.conditions();
        conditions.map(move |(field, when)| (format!("moving[{i}].{field}"), when))
    });
    let given = entry.particles.iter().flat_map(|own| {
        let given = own.given_off.iter();
        given.map(|given| &given.when)
    });
    let conditions = (drawn.enumerate().map(|(i, when)| ("states", i, when)))
        .chain((animated.enumerate()).map(|(i, when)| ("animation.states", i, when)))
        .chain((glowing.enumerate()).map(|(i, when)| ("glow.states", i, when)))
        .map(|(list, i, when)| (format!("{list}[{i}].when"), when))
        .chain(moving)
        .chain(entry.model.iter().flat_map(model::Model::conditions))
        .chain(
            (given.enumerate()).map(|(i, when)| (format!("particles.given_off[{i}].when"), when)),
        )
        .chain(entry.sounds.iter().flat_map(SoundsOfBlock::conditions));
    for (field, when) in conditions {
        for (property, Condition(values)) in when {
            let known = properties
                .iter()
                .find(|known| known.name == *property)
                .is_some_and(|known| values.iter().all(|value| known.values.contains(value)));
            if !known {
                errors.push(ContentError::OutOfRange {
                    at: origin.at_one(&format!("\"{property}\""), &field),
                    expected: "a property of the block and values it has",
                });
            }
        }
    }
}

/// Where an appearance entry comes from, for its errors.
pub(super) struct EntryAt<'a> {
    /// As messages name the pack folder (`content/mossholm`).
    pub(super) pack_dir: &'a str,
    /// The file as messages name it (`content/ns/assets/blocks/block.ron`).
    pub(super) file: &'a str,
    /// The block (type) the file draws (`ns:block`).
    pub(super) block: &'a str,
    /// The file's text, to find a value's line.
    pub(super) src: &'a str,
}

impl EntryAt<'_> {
    /// `file:line: field`, or `file: field` if the value cannot be found in the text.
    pub(super) fn at(&self, needle: &str, field: &str) -> String {
        match line_of(self.src, needle) {
            Some(line) => format!("{}:{line}: {field}", self.file),
            None => format!("{}: {field}", self.file),
        }
    }

    /// [`Self::at`] for a field of one entry of a list, which its number tells: the line only when
    /// `needle` stands once in the file.
    pub(super) fn at_one(&self, needle: &str, field: &str) -> String {
        if self.src.matches(needle).count() == 1 {
            self.at(needle, field)
        } else {
            format!("{}: {field}", self.file)
        }
    }

    /// An unknown texture `name` written at `at`: the block and the PNG that would provide it.
    pub(super) fn unknown_texture(&self, at: String, name: &str) -> ContentError {
        ContentError::UnknownTexture {
            at,
            block: self.block.to_owned(),
            texture: name.to_owned(),
            expected: format!("{}/assets/textures/blocks/{name}.png", self.pack_dir),
        }
    }
}

/// The rules serde cannot check: its looks' (`states::check_looks`), then those of what the
/// block has once.
pub(super) fn check_entry(
    origin: &EntryAt<'_>,
    entry: &AppearanceEntry,
    textures: &TextureSet,
    errors: &mut Vec<ContentError>,
) {
    let at = |needle: &str, field: &str| origin.at(needle, field);
    states::check_looks(origin, entry, textures, errors);
    moving::check(origin, entry, textures, errors);
    model::check(origin, entry, textures, errors);
    if let Some(animation) = &entry.animation {
        let speeds = animation.states.iter().map(|states| states.speed);
        if speeds
            .chain([animation.speed])
            .any(|speed| speed.is_nan() || speed.abs() > MAX_ANIMATION_SPEED)
        {
            errors.push(ContentError::OutOfRange {
                at: at("animation:", "animation"),
                expected: "speeds between -8 and 8 times the texture's own",
            });
        }
        if animation
            .states
            .iter()
            .any(|states| states.when.is_empty() || states.when.values().any(|v| v.0.is_empty()))
        {
            errors.push(ContentError::OutOfRange {
                at: at("animation:", "animation.states"),
                expected: "a condition in each entry, with a value for each property",
            });
        }
        let animated = entry
            .played_textures()
            .any(|name| textures.is_animated(name));
        if !animated {
            errors.push(ContentError::OutOfRange {
                at: at("animation:", "animation"),
                expected: "a texture of the block with a `.mossmeta` animation beside its PNG",
            });
        }
    }
    if let Some(glow) = &entry.glow {
        let mut states = glow.states.iter();
        if states.any(|state| state.when.is_empty() || state.when.values().any(|v| v.0.is_empty()))
        {
            errors.push(ContentError::OutOfRange {
                at: at("glow:", "glow.states"),
                expected: "a condition in each entry, with a value for each property",
            });
        }
        let mut glowing = entry
            .played_textures()
            .filter(|&name| textures.glows(name))
            .peekable();
        if glowing.peek().is_none() {
            errors.push(ContentError::OutOfRange {
                at: at("glow:", "glow"),
                expected: "a texture of the block with a `<name>_glow.png` beside its PNG",
            });
        }
        if glow.goes_off() && glowing.any(|name| textures.has_tiles(name)) {
            errors.push(ContentError::OutOfRange {
                at: at("glow:", "glow"),
                expected: "no glow turned off on a texture with tiles",
            });
        }
    }
    if let Some(problem) = entry.offset.as_ref().and_then(OffsetEntry::problem) {
        errors.push(ContentError::OutOfRange {
            at: at("offset:", "offset"),
            expected: problem,
        });
    }
    if let Some(Connect {
        with: ConnectWith::Blocks(names),
        ..
    }) = &entry.connect
        && names.is_empty()
    {
        errors.push(ContentError::EmptyTable(at("connect:", "connect.with")));
    }
    let tiles = |name: &str| textures.has_tiles(name);
    if entry.fluid.is_some() && entry.played_textures().any(tiles) {
        errors.push(ContentError::OutOfRange {
            at: at("fluid:", "fluid"),
            expected: "no texture with tiles on a fluid",
        });
    }
    if let Some(fluid) = &entry.fluid {
        if parse_hex_color(&fluid.fog_color).is_none() {
            errors.push(ContentError::InvalidColor {
                at: at("fog_color:", "fluid.fog_color"),
                value: fluid.fog_color.clone(),
            });
        }
        if !(1..=MAX_FLUID_FOG_DISTANCE).contains(&fluid.fog_distance) {
            errors.push(ContentError::OutOfRange {
                at: at("fog_distance:", "fluid.fog_distance"),
                expected: "1 to 1024 blocks",
            });
        }
        if let Some(flow) = &fluid.flow
            && !textures.contains(flow.as_str())
        {
            errors.push(origin.unknown_texture(at(&format!("\"{flow}\""), "fluid.flow"), flow));
        }
    }
}
