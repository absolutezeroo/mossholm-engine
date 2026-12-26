//! What an item looks like in the hand (ADR 0023), read from packs.
//!
//! `assets/items/<name>.ron` is about the pack's own item `pack:name`: a model
//! (`.glb`), or a picture the client gives thickness to, and how the hand holds it. An item that
//! places a block needs no file: it is drawn as that block.
//!
//! Looks only: neither in the content hash nor sent to clients.
//!
//! An item is drawn upright in a space of its own, in blocks: its head up (+Y), the edge it strikes
//! with forward (-Z), its grip at the origin. [`HandPlace`] says how the hand holds that.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::{
    ContentError, LoadError, file_stem, is_pack_path, items::ItemRegistry, pack::PackManifest,
    parse_ron_with,
};

/// The most bytes one item look file may have, checked before it is parsed.
pub const MAX_ITEM_LOOK_FILE_BYTES: usize = 16 * 1024;
/// The most bytes an item's `.glb` may have, checked before it is loaded. The images in it are
/// bounded by that alone: a pack is installed by who plays, never sent.
pub const MAX_ITEM_MODEL_BYTES: u64 = 4 * 1024 * 1024;
/// The largest side of an item's picture, in pixels, checked before it is decoded: each pixel on an
/// edge is a face of its own.
pub const MAX_ITEM_PICTURE_SIDE: u32 = 64;
/// How far from the hand an item may be held, in blocks along each axis.
const FARTHEST: f32 = 2.0;
/// How much larger or smaller than drawn an item may be.
const SIZES: std::ops::RangeInclusive<f32> = 0.05..=4.0;

/// One pack's item looks as the caller read them.
#[derive(Clone, Copy, Debug)]
pub struct ItemLookPack<'a, S> {
    /// Its folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `assets/items/`: `(file name, contents)`.
    pub files: &'a [(S, S)],
}

/// Contents of an `assets/items/<name>.ron` file.
///
/// ```ron
/// // content/mymod/assets/items/digger.ron
/// (picture: "assets/textures/items/digger.png", hand: (size: 1.2))
/// ```
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemLookFile {
    /// A `.glb` from the pack's folder.
    #[serde(default)]
    model: Option<String>,
    /// A square `.png` from the pack's folder, its item drawn along the diagonal: the grip near the
    /// lower left, the head at the upper right, the edge it strikes with on the upper left.
    #[serde(default)]
    picture: Option<String>,
    /// How the item is held: its size and its place in the hand.
    #[serde(default)]
    hand: HandPlace,
}

/// How the hand holds an item, over what its kind (a model, a picture, a block) has by itself.
#[derive(Clone, Copy, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandPlace {
    /// Degrees about x, then y, then z, from an arm that hangs.
    #[serde(default)]
    pub turn: Option<[f32; 3]>,
    /// Where its origin is from the middle of the hand, in blocks, the player facing -Z.
    #[serde(default)]
    pub offset: Option<[f32; 3]>,
    /// Times as large as drawn; a picture is a block a side.
    #[serde(default)]
    pub size: Option<f32>,
}

/// What an item is drawn from, its path from the content folder.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ItemDrawn {
    Model(String),
    Picture(String),
    /// The block it places.
    Block,
}

/// What an item looks like.
#[derive(Clone, PartialEq, Debug)]
pub struct ItemLook {
    pub drawn: ItemDrawn,
    pub hand: HandPlace,
    /// The file that says so, as messages show it.
    pub file: String,
}

/// The looks of the items of `packs`, by item (`pack:name`), every error collected.
pub fn load_item_looks<S: AsRef<str>>(
    packs: &[ItemLookPack<'_, S>],
) -> Result<BTreeMap<String, ItemLook>, LoadError> {
    let mut looks = BTreeMap::new();
    let mut errors = Vec::new();
    for pack in packs {
        for (name, src) in pack.files {
            let (name, src) = (name.as_ref(), src.as_ref());
            let file = format!("{}/assets/items/{name}", pack.dir);
            let Some(stem) = file_stem(name, "ron") else {
                errors.push(ContentError::InvalidFileName {
                    file,
                    extension: "ron",
                });
                continue;
            };
            let id = &pack.manifest.id;
            match read(id, &file, src) {
                Ok(look) => {
                    looks.insert(format!("{id}:{stem}"), look);
                }
                Err(error) => errors.push(error),
            }
        }
    }
    if errors.is_empty() {
        Ok(looks)
    } else {
        Err(LoadError::Invalid(errors))
    }
}

fn read(pack: &str, file: &str, src: &str) -> Result<ItemLook, ContentError> {
    let refused = |message: String| ContentError::ItemLook {
        at: file.to_owned(),
        message,
    };
    if src.len() > MAX_ITEM_LOOK_FILE_BYTES {
        return Err(refused(format!(
            "{} bytes, at most {MAX_ITEM_LOOK_FILE_BYTES}",
            src.len()
        )));
    }
    // `implicit_some`: the file writes `size: 1.2`, not `Some(1.2)`.
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    let read =
        parse_ron_with::<ItemLookFile>(&options, src).map_err(|error| ContentError::Parse {
            file: file.to_owned(),
            error,
        })?;
    let within = |path: String, extension: &str| {
        if is_pack_path(&path, extension) {
            Ok(format!("{pack}/{path}"))
        } else {
            Err(refused(format!(
                "`{path}`: expected a path as `folder/name.{extension}`"
            )))
        }
    };
    let drawn = match (read.model, read.picture) {
        (Some(_), Some(_)) => {
            return Err(refused("a `model` or a `picture`, not both".to_owned()));
        }
        (Some(model), None) => ItemDrawn::Model(within(model, "glb")?),
        (None, Some(picture)) => ItemDrawn::Picture(within(picture, "png")?),
        (None, None) => ItemDrawn::Block,
    };
    let hand = read.hand;
    // `contains` and `<=` are false for what is no number.
    if !(hand.turn.iter().flatten()).all(|degrees| degrees.abs() <= 360.0) {
        return Err(refused("a `turn` takes -360 to 360 degrees".to_owned()));
    }
    if !(hand.offset.iter().flatten()).all(|blocks| blocks.abs() <= FARTHEST) {
        return Err(refused(format!(
            "an `offset` takes -{FARTHEST} to {FARTHEST} blocks"
        )));
    }
    if !(hand.size.iter()).all(|size| SIZES.contains(size)) {
        let (least, most) = SIZES.into_inner();
        return Err(refused(format!("a `size` takes {least} to {most}")));
    }
    Ok(ItemLook {
        drawn,
        hand,
        file: file.to_owned(),
    })
}

/// The looks that are never seen and the items never drawn, one line each: a look for no item of
/// `items`, a look without a model nor a picture for an item that places nothing, an item that has
/// neither a look nor a block. The first two are mistakes ([`Err`]).
#[must_use]
pub fn check_item_looks(
    looks: &BTreeMap<String, ItemLook>,
    items: &ItemRegistry,
) -> Vec<Result<String, String>> {
    let names: BTreeSet<&str> = items.iter().map(|(_, item)| item.name.as_str()).collect();
    let of_nothing = looks
        .iter()
        .filter(|(name, _)| !names.contains(name.as_str()))
        .map(|(name, look)| Err(format!("{}: `{name}` is no item", look.file)));
    let unseen = items.iter().filter_map(|(_, item)| {
        let name = &item.name;
        match looks.get(name) {
            _ if item.places.is_some() => None,
            Some(look) => (look.drawn == ItemDrawn::Block).then(|| {
                let file = &look.file;
                Err(format!(
                    "{file}: `{name}` places no block: a `model` or a `picture`"
                ))
            }),
            None => Some(Ok(format!("`{name}` has no look: an empty hand is seen"))),
        }
    });
    of_nothing.chain(unseen).collect()
}

#[cfg(test)]
mod tests;
