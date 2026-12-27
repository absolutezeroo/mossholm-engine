//! The rules of a blocky character file, of its layer images and of a look
//! (`docs/specs/characters.md`, "Rules checked").

use std::collections::{BTreeMap, BTreeSet};

use super::{
    BodyShape, GeometryPart, LayerPixels, Look, MAX_LAYOUT_SIDE, MAX_LOOK_NAME_BYTES,
    MAX_LOOK_PARTS, MAX_RAMPS, MAX_SKIN_LAYERS, MAX_TINT_CHANNELS, PartClip, RAMP_LEN, SkinLayer,
    SkinsDef, added_by,
};
use crate::animations::{BodySlot, MAX_CLIP_FADE_MS, MAX_CLIP_NAME_BYTES, STRIDE_RANGE};
use crate::particles::part_problems;
use crate::sounds;
use crate::{ContentError, parse_hex_color};

// The messages of `check_part` spell these out (`&'static str`).
const _: () = assert!(MAX_CLIP_NAME_BYTES == 64 && MAX_CLIP_FADE_MS == 2000);

/// Why a look is refused: a pack's defaults, or a look a client asks for.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum LookError {
    #[error("unknown body shape `{0}`")]
    UnknownShape(String),
    #[error("unknown layer category `{0}`")]
    UnknownCategory(String),
    #[error("unknown skin layer `{0}`")]
    UnknownLayer(String),
    #[error("layer `{layer}` is not of category `{category}`")]
    WrongCategory { layer: String, category: String },
    #[error("layer `{layer}` is not drawn on body shape `{shape}`")]
    WrongShape { layer: String, shape: String },
    #[error("{0} layers, past the {MAX_SKIN_LAYERS} a look may hold")]
    TooManyLayers(usize),
    #[error("{0} colours, past the {MAX_TINT_CHANNELS} a look may hold")]
    TooManyColors(usize),
    #[error("palettes `{first}` and `{second}` both colour the channel `{channel}`")]
    SameChannel {
        channel: String,
        first: String,
        second: String,
    },
    #[error("unknown tint channel `{0}`")]
    UnknownChannel(String),
    #[error("no colour for tint channel `{0}`")]
    MissingColor(String),
    #[error("colour {index} of channel `{channel}` is past its palette")]
    ColorOutOfRange { channel: String, index: u8 },
    #[error(
        "body shape `{shape}` wears layer `{layer}` in category `{category}`: no look changes or removes its body"
    )]
    NotItsBody {
        shape: String,
        category: String,
        layer: String,
    },
    #[error("unknown part `{0}`")]
    UnknownPart(String),
    #[error("parts `{first}` and `{second}` both take the slot `{slot}`")]
    SameSlot {
        slot: String,
        first: String,
        second: String,
    },
    #[error("{0} parts, past the {MAX_LOOK_PARTS} a look may wear")]
    TooManyParts(usize),
}

/// Checks a look against the file: a known shape, at most [`MAX_SKIN_LAYERS`] known layers of
/// that shape, each under its own category, its shape's body worn as it is, at most
/// [`MAX_TINT_CHANNELS`] colours, an entry in range for every channel of the character's own file (and
/// for those packs add that it names, none for an unknown one), and at most [`MAX_LOOK_PARTS`] known
/// parts, each of a slot of its own. The first problem found is returned.
pub fn validate_look(def: &SkinsDef, look: &Look) -> Result<(), LookError> {
    let Some(shape) = def.shapes.get(&look.shape) else {
        return Err(LookError::UnknownShape(look.shape.clone()));
    };
    if look.layers.len() > MAX_SKIN_LAYERS {
        return Err(LookError::TooManyLayers(look.layers.len()));
    }
    for (category, id) in &look.layers {
        if !def.categories.contains(category) {
            return Err(LookError::UnknownCategory(category.clone()));
        }
        let Some(layer) = def.layers.get(id) else {
            return Err(LookError::UnknownLayer(id.clone()));
        };
        if layer.category != *category {
            return Err(LookError::WrongCategory {
                layer: id.clone(),
                category: category.clone(),
            });
        }
        if layer.shape != look.shape {
            return Err(LookError::WrongShape {
                layer: id.clone(),
                shape: look.shape.clone(),
            });
        }
    }
    for (category, layer) in &shape.body {
        if look.layers.get(category) != Some(layer) {
            return Err(LookError::NotItsBody {
                shape: look.shape.clone(),
                category: category.clone(),
                layer: layer.clone(),
            });
        }
    }
    if look.colors.len() > MAX_TINT_CHANNELS {
        return Err(LookError::TooManyColors(look.colors.len()));
    }
    let known = |id: &String| def.channels.contains(id) || def.recolored_by(id).is_some();
    if let Some(channel) = look.colors.keys().find(|id| !known(id)) {
        return Err(LookError::UnknownChannel(channel.clone()));
    }
    if let Some(channel) = def.own_channels().find(|c| !look.colors.contains_key(*c)) {
        return Err(LookError::MissingColor(channel.clone()));
    }
    let mut recolored = BTreeMap::new();
    for (id, &index) in &look.colors {
        let entries = def.palettes.get(id).map_or(0, Vec::len);
        if usize::from(index) >= entries {
            return Err(LookError::ColorOutOfRange {
                channel: id.clone(),
                index,
            });
        }
        if let Some(channel) = def.recolored_by(id)
            && let Some(first) = recolored.insert(channel, id)
        {
            return Err(LookError::SameChannel {
                channel: channel.to_owned(),
                first: first.clone(),
                second: id.clone(),
            });
        }
    }
    if look.parts.len() > MAX_LOOK_PARTS {
        return Err(LookError::TooManyParts(look.parts.len()));
    }
    let mut slots = BTreeMap::new();
    for id in &look.parts {
        let Some(part) = def.parts.get(id) else {
            return Err(LookError::UnknownPart(id.clone()));
        };
        if let Some(first) = slots.insert(&part.slot, id) {
            return Err(LookError::SameSlot {
                slot: part.slot.clone(),
                first: first.clone(),
                second: id.clone(),
            });
        }
    }
    Ok(())
}

/// Checks a layer's decoded image: its size is its shape's layout, the buffer holds exactly
/// its texels, and every texel has alpha 0 or 255, blue 0, and (when covered) a channel code
/// the layer has a name for ([`SkinsDef::layer_codes`]). Each rule reports its first offending texel.
#[must_use]
pub fn validate_layer_pixels(
    def: &SkinsDef,
    layer_id: &str,
    pixels: &LayerPixels<'_>,
) -> Vec<ContentError> {
    let mut errors = Vec::new();
    let at = format!("layers.{layer_id}.image");
    let Some(layer) = def.layers.get(layer_id) else {
        errors.push(ContentError::UnknownName {
            at: "layers".into(),
            kind: "layer",
            name: layer_id.to_owned(),
        });
        return errors;
    };
    if let Some(shape) = def.shapes.get(&layer.shape)
        && shape.layout != (pixels.width, pixels.height)
    {
        errors.push(ContentError::OutOfRange {
            at: at.clone(),
            expected: "the size of its shape's layout",
        });
    }
    let texels = usize::from(pixels.width) * usize::from(pixels.height);
    if pixels.rgba.len() != texels * 4 {
        errors.push(ContentError::OutOfRange {
            at,
            expected: "4 bytes (RGBA8) per texel of the image",
        });
        return errors;
    }
    // Those that name nothing were told with the file.
    let codes = def.layer_codes(layer).map_or(0, |codes| codes.len());
    let mut seen = BTreeSet::new();
    for (i, &[_shade, channel, blue, alpha]) in pixels.rgba.as_chunks::<4>().0.iter().enumerate() {
        let problem = if alpha != 0 && alpha != 255 {
            Some("alpha 0 or 255")
        } else if blue != 0 {
            Some("blue 0 (reserved)")
        } else if alpha == 255 && usize::from(channel) >= codes {
            Some(
                "a channel code below the count of channels and fixed ramps, or of the layer's `codes`",
            )
        } else {
            None
        };
        if let Some(expected) = problem
            && seen.insert(expected)
        {
            let width = usize::from(pixels.width).max(1);
            errors.push(ContentError::OutOfRange {
                at: format!("layers.{layer_id}.image ({}, {})", i % width, i / width),
                expected,
            });
        }
    }
    errors
}

/// Checks what serde cannot and returns **every** violation (empty = valid): node names,
/// shapes and their layouts, channels and fixed ramps, palettes of ramps, categories, layers,
/// geometry parts and the default look.
#[must_use]
pub fn validate_skins(def: &SkinsDef) -> Vec<ContentError> {
    let mut errors = Vec::new();
    let unknown = |errors: &mut Vec<ContentError>, at: String, kind: &'static str, name: &str| {
        errors.push(ContentError::UnknownName {
            at,
            kind,
            name: name.to_owned(),
        });
    };

    // Nodes.
    if def.bones.is_empty() {
        errors.push(ContentError::EmptyTable("bones".into()));
    }
    let mut nodes = BTreeSet::new();
    for (field, names) in [
        ("bones", &def.bones),
        ("secondary_bones", &def.secondary_bones),
        ("attach_points", &def.attach_points),
    ] {
        for name in names {
            if !nodes.insert(name.as_str()) {
                errors.push(ContentError::DuplicateId {
                    at: field.into(),
                    name: name.clone(),
                });
            }
        }
    }

    check_anatomy(&mut errors, def);

    // Every name a look carries must fit the wire (1 to 32 bytes of `[a-z0-9_/]`).
    let names = def
        .shapes
        .keys()
        .map(|n| ("shapes", n))
        .chain(def.categories.iter().map(|n| ("categories", n)))
        .chain(def.layers.keys().map(|n| ("layers", n)))
        .chain(def.channels.iter().map(|n| ("channels", n)))
        .chain(def.parts.keys().map(|n| ("parts", n)));
    for (at, name) in names {
        if !is_look_name(name) {
            errors.push(ContentError::InvalidLookName {
                at: at.into(),
                name: name.clone(),
            });
        }
    }

    // Shapes.
    if def.shapes.is_empty() {
        errors.push(ContentError::EmptyTable("shapes".into()));
    }
    for (id, shape) in &def.shapes {
        check_shape(&mut errors, &format!("shapes.{id}"), shape);
    }

    // Channels and fixed ramps.
    if def.channels.is_empty() {
        errors.push(ContentError::EmptyTable("channels".into()));
    }
    if def.channels.len() > MAX_TINT_CHANNELS {
        errors.push(ContentError::OutOfRange {
            at: "channels".into(),
            expected: "at most 16 channels",
        });
    }
    let mut channels = BTreeSet::new();
    for channel in &def.channels {
        if !channels.insert(channel.as_str()) {
            errors.push(ContentError::DuplicateId {
                at: "channels".into(),
                name: channel.clone(),
            });
        }
    }
    for (name, ramp) in &def.fixed {
        if channels.contains(name.as_str()) {
            errors.push(ContentError::DuplicateId {
                at: "fixed".into(),
                name: name.clone(),
            });
        }
        check_ramp(&mut errors, &format!("fixed.{name}"), ramp);
    }
    if def.ramp_count() > MAX_RAMPS {
        errors.push(ContentError::OutOfRange {
            at: "fixed".into(),
            expected: "at most 256 channels and fixed ramps together",
        });
    }

    // Palettes.
    for (channel, entries) in &def.palettes {
        let at = format!("palettes.{channel}");
        if !channels.contains(channel.as_str()) {
            unknown(&mut errors, at.clone(), "channel", channel);
        }
        check_palette(&mut errors, &at, entries);
    }
    for channel in &def.channels {
        if !def.palettes.contains_key(channel) {
            errors.push(ContentError::MissingEntry {
                at: "palettes".into(),
                name: channel.clone(),
            });
        }
    }

    // Categories and layers.
    if def.categories.is_empty() {
        errors.push(ContentError::EmptyTable("categories".into()));
    }
    let mut categories = BTreeSet::new();
    for category in &def.categories {
        if !categories.insert(category.as_str()) {
            errors.push(ContentError::DuplicateId {
                at: "categories".into(),
                name: category.clone(),
            });
        }
    }
    for (id, layer) in &def.layers {
        if !categories.contains(layer.category.as_str()) {
            unknown(
                &mut errors,
                format!("layers.{id}.category"),
                "category",
                &layer.category,
            );
        }
        if !def.shapes.contains_key(&layer.shape) {
            unknown(
                &mut errors,
                format!("layers.{id}.shape"),
                "body shape",
                &layer.shape,
            );
        }
        check_path(
            &mut errors,
            format!("layers.{id}.image"),
            &layer.image,
            ".png",
        );
        check_codes(&mut errors, def, &format!("layers.{id}"), layer);
    }

    // Bodies: each shape wears at least one layer, of its own, in a known category.
    for (id, shape) in &def.shapes {
        check_body(&mut errors, def, &format!("shapes.{id}"), id, shape);
    }

    // Geometry parts.
    for (id, part) in &def.parts {
        let at = format!("parts.{id}");
        check_part(&mut errors, &at, part);
        check_part_on(&mut errors, def, &at, part);
    }

    // The default look.
    if let Err(error) = validate_look(def, &def.defaults) {
        errors.push(ContentError::InvalidLook {
            at: "defaults".into(),
            error,
        });
    }
    errors
}

/// What the bones are for: each one listed, and each of an arm in one place.
fn check_anatomy(errors: &mut Vec<ContentError>, def: &SkinsDef) {
    let said = &def.anatomy;
    let bones: [(&str, &[String]); 5] = [
        ("core", &said.core[..]),
        ("torso", said.torso.as_slice()),
        ("head", said.head.as_slice()),
        ("right_arm", &said.right_arm),
        ("left_arm", &said.left_arm),
    ];
    for (field, names) in bones {
        for name in names.iter().filter(|name| !def.bones.contains(name)) {
            errors.push(ContentError::UnknownName {
                at: format!("anatomy.{field}"),
                kind: "bone",
                name: name.clone(),
            });
        }
    }
    let mut arms = BTreeSet::new();
    for (field, names) in &bones[3..] {
        for name in names.iter().filter(|name| !arms.insert(*name)) {
            errors.push(ContentError::DuplicateId {
                at: format!("anatomy.{field}"),
                name: name.clone(),
            });
        }
    }
    let mut holders = def.bones.iter().chain(&def.attach_points);
    if let Some(hand) = &said.hand
        && !holders.any(|node| node == hand)
    {
        errors.push(ContentError::UnknownName {
            at: "anatomy.hand".into(),
            kind: "bone or attach point",
            name: hand.clone(),
        });
    }
}

/// What a shape says of itself, whatever character has it.
pub(super) fn check_shape(errors: &mut Vec<ContentError>, at: &str, shape: &BodyShape) {
    check_path(errors, format!("{at}.model"), &shape.model, ".glb");
    let (w, h) = shape.layout;
    if !(1..=MAX_LAYOUT_SIDE).contains(&w) || !(1..=MAX_LAYOUT_SIDE).contains(&h) {
        errors.push(ContentError::OutOfRange {
            at: format!("{at}.layout"),
            expected: "sides from 1 to 256 texels",
        });
    }
    let mut own = BTreeSet::new();
    for overlay in &shape.overlays {
        if !own.insert(overlay.as_str()) {
            errors.push(ContentError::DuplicateId {
                at: format!("{at}.overlays"),
                name: overlay.clone(),
            });
        }
    }
}

/// The body of the shape `id`: at least one layer, of its own, in categories the character `def` has.
pub(super) fn check_body(
    errors: &mut Vec<ContentError>,
    def: &SkinsDef,
    at: &str,
    id: &str,
    shape: &BodyShape,
) {
    let at = format!("{at}.body");
    if shape.body.is_empty() {
        errors.push(ContentError::EmptyTable(at.clone()));
    }
    if shape.body.len() > MAX_SKIN_LAYERS {
        errors.push(ContentError::OutOfRange {
            at: at.clone(),
            expected: "at most 8 layers, the most a look holds",
        });
    }
    for (category, layer_id) in &shape.body {
        let at = format!("{at}.{category}");
        if !def.categories.contains(category) {
            errors.push(ContentError::UnknownName {
                at: at.clone(),
                kind: "category",
                name: category.clone(),
            });
        }
        let error = match def.layers.get(layer_id) {
            None => Some(LookError::UnknownLayer(layer_id.clone())),
            Some(layer) if layer.category != *category => Some(LookError::WrongCategory {
                layer: layer_id.clone(),
                category: category.clone(),
            }),
            Some(layer) if layer.shape != id => Some(LookError::WrongShape {
                layer: layer_id.clone(),
                shape: id.to_owned(),
            }),
            Some(_) => None,
        };
        if let Some(error) = error {
            errors.push(ContentError::InvalidLook { at, error });
        }
    }
}

/// A layer's codes: channels and fixed ramps there are, as many as a byte counts.
pub(super) fn check_codes(
    errors: &mut Vec<ContentError>,
    def: &SkinsDef,
    at: &str,
    layer: &SkinLayer,
) {
    let at = format!("{at}.codes");
    if layer.codes.len() > MAX_RAMPS {
        errors.push(ContentError::OutOfRange {
            at,
            expected: "at most 256 channels and fixed ramps",
        });
        return;
    }
    let mut unknown = layer.codes.iter();
    if let Some(name) = unknown.find(|name| def.channel_code(name).is_none()) {
        errors.push(ContentError::UnknownName {
            at,
            kind: "channel or fixed ramp",
            name: name.clone(),
        });
    }
}

/// A palette: 1 to [`MAX_RAMPS`] ramps.
pub(super) fn check_palette(errors: &mut Vec<ContentError>, at: &str, entries: &[Vec<String>]) {
    if entries.is_empty() {
        errors.push(ContentError::EmptyTable(at.to_owned()));
    }
    if entries.len() > MAX_RAMPS {
        errors.push(ContentError::OutOfRange {
            at: at.to_owned(),
            expected: "at most 256 ramps",
        });
    }
    for (i, ramp) in entries.iter().enumerate() {
        check_ramp(errors, &format!("{at}[{i}]"), ramp);
    }
}

/// What a part says of itself, whatever character wears it.
pub(super) fn check_part(errors: &mut Vec<ContentError>, at: &str, part: &GeometryPart) {
    if !is_look_name(&part.slot) {
        errors.push(ContentError::InvalidLookName {
            at: format!("{at}.slot"),
            name: part.slot.clone(),
        });
    }
    check_path(errors, format!("{at}.model"), &part.model, ".glb");
    errors.extend(
        part_problems(&part.particles).map(|message| ContentError::Particles {
            at: at.to_owned(),
            message,
        }),
    );
    errors.extend(
        sounds::part_problems(&part.sounds).map(|message| ContentError::Sounds {
            at: at.to_owned(),
            message,
        }),
    );
    for (slot, played) in &part.plays {
        errors.extend(
            (played.problems(*slot)).map(|expected| ContentError::OutOfRange {
                at: format!("{at}.plays.{}", slot.name()),
                expected,
            }),
        );
    }
}

impl PartClip {
    /// What it should have said, played for `slot`; nothing when all of it is right.
    pub(crate) fn problems(&self, slot: BodySlot) -> impl Iterator<Item = &'static str> {
        let fits = |stride: f32| slot.takes_stride() && STRIDE_RANGE.contains(&stride);
        let problems = [
            (
                self.clip.is_empty() || self.clip.len() > MAX_CLIP_NAME_BYTES,
                "a clip's name of 1 to 64 bytes",
            ),
            (
                !self.stride.is_none_or(fits),
                "a `stride` of 0.1 to 20 blocks, and only for what goes on the ground or climbs",
            ),
            (
                self.fade_ms.is_some_and(|fade| fade > MAX_CLIP_FADE_MS),
                "a `fade_ms` of at most 2000",
            ),
        ];
        (problems.into_iter()).filter_map(|(wrong, expected)| wrong.then_some(expected))
    }
}

/// What a part says of the character `def`: where it hangs from, and what it hides.
pub(super) fn check_part_on(
    errors: &mut Vec<ContentError>,
    def: &SkinsDef,
    at: &str,
    part: &GeometryPart,
) {
    let mut nodes = (def.bones.iter())
        .chain(&def.secondary_bones)
        .chain(&def.attach_points);
    if !nodes.any(|node| *node == part.attach) {
        errors.push(ContentError::UnknownName {
            at: format!("{at}.attach"),
            kind: "bone or attach point",
            name: part.attach.clone(),
        });
    }
    let shapes = || def.shapes.values();
    // A shape of a pack may wear anything as its body, which `SkinsDef::drawn` keeps: it forbids no part.
    let own = || def.shapes.iter().filter(|(id, _)| added_by(id).is_none());
    for hidden in &part.hides {
        if own().any(|(_, shape)| shape.body.contains_key(hidden)) {
            errors.push(ContentError::OutOfRange {
                at: format!("{at}.hides"),
                expected: "overlays or categories outside every shape's body: nothing hides the body",
            });
        } else if !shapes().any(|shape| shape.overlays.contains(hidden))
            && !def.categories.contains(hidden)
        {
            errors.push(ContentError::UnknownName {
                at: format!("{at}.hides"),
                kind: "overlay or category",
                name: hidden.clone(),
            });
        }
    }
}

/// A name a character's file may give: 1 to [`MAX_LOOK_NAME_BYTES`] bytes of `[a-z0-9_/]`. A look
/// also carries the names of the layers and parts other packs add, `pack:name`.
pub(super) fn is_look_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_LOOK_NAME_BYTES
        && name
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'/'))
}

/// A ramp: exactly [`RAMP_LEN`] colours in `#rrggbb`.
fn check_ramp(errors: &mut Vec<ContentError>, at: &str, ramp: &[String]) {
    if ramp.len() != RAMP_LEN {
        errors.push(ContentError::OutOfRange {
            at: at.to_owned(),
            expected: "exactly 8 colours, dark to light",
        });
    }
    for (i, color) in ramp.iter().enumerate() {
        if parse_hex_color(color).is_none() {
            errors.push(ContentError::InvalidColor {
                at: format!("{at}[{i}]"),
                value: color.clone(),
            });
        }
    }
}

/// A path handed to the client's asset loader: relative, `/`-separated `[a-z0-9_.-]`
/// components, no `.` or `..` component (nothing outside the pack), no asset source (`x://`)
/// or label (`#`), ending in `extension`.
pub(super) fn check_path(errors: &mut Vec<ContentError>, at: String, path: &str, extension: &str) {
    let valid = path.ends_with(extension)
        && path.split('/').all(|part| {
            !matches!(part, "" | "." | "..")
                && part
                    .bytes()
                    .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-'))
        });
    if !valid {
        errors.push(ContentError::InvalidPath {
            at,
            path: path.to_owned(),
        });
    }
}
