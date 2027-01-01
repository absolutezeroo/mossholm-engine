//! What an item looks like in the hand (ADR 0023), read from packs.
//!
//! `assets/items/<name>.ron` is about the pack's own item `pack:name`: a model
//! (`.glb`), or a picture the client gives thickness to, and how the hand holds it. An item that
//! places a block needs no file: it is drawn as that block. The file also says what is written of the item under
//! the pointer: a text of its own, and the colour of its name; the light its player sees by while holding it;
//! what is seen of it on who wears it ([`WornLook`]); and
//! what is heard and seen as it breaks, which `assets/ui/items.ron` ([`EveryItem`]) says of every item.
//!
//! Looks only: neither in the content hash nor sent to clients.
//!
//! An item is drawn upright in a space of its own, in blocks: its head up (+Y), the edge it strikes
//! with forward (-Z), its grip at the origin. [`HandPlace`] says how the hand holds that, as the
//! others see it and, where it differs, as its own player does in first person. [`IconPlace`] says how a slot shows a block.

mod every;

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::light::{Emission, MAX_LIGHT_LEVEL};
use serde::Deserialize;

use crate::lying_looks::{LyingLook, LyingMoment};
use crate::{
    ContentError, LoadError, file_stem, is_pack_path, items::ItemRegistry, lang::is_text_key,
    pack::PackManifest, parse_ron_with, screens::is_color, skins::WornLook,
};

pub use every::{EveryItem, MAX_EVERY_ITEM_FILE_BYTES, load_every_item};

/// The most pictures an item that is drawn goes through (`drawn`).
pub const MAX_DRAWN_PICTURES: usize = 16;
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
    /// For an item drawn before it is let go (`drawn` in its file), the pictures it goes through in the hand as it gathers
    /// power, in growing order: `[(from: 0, picture: "..."), (from: 60, picture: "...")]`; 16 at most.
    #[serde(default)]
    drawn: Vec<DrawnPictureFile>,
    /// The picture of a stack that carries an improvement (`rules/improvements/`), in the slots, in the hand, on the ground
    /// and in the air, drawn as `picture` is. One that is drawn goes through `drawn` all the same. Left out, it looks as any other.
    #[serde(default)]
    improved: Option<String>,
    /// How the item is held: its size and its place in the hand.
    #[serde(default)]
    hand: HandPlace,
    /// How its own player sees it held in first person, where that is not as `hand` says: the arm is
    /// raised in front of the eyes there.
    #[serde(default)]
    first_person: HandPlace,
    /// How the block it places, or its model, is drawn in a slot; nothing for an item with a picture of its own.
    #[serde(default)]
    icon: IconPlace,
    /// What a stack of it that lies in the world looks and sounds like, over what `assets/ui/lying.ron` says of
    /// every item.
    #[serde(default)]
    ground: LyingLook,
    /// What is written under its name while the pointer is on it: a key of the language files, as
    /// `mymod.item.digger.words`. Its text may have several lines.
    #[serde(default)]
    words: Option<String>,
    /// The colour of its name there, `RRGGBB` or `RRGGBBAA`, instead of the slot's `tip_color`.
    #[serde(default)]
    name_color: Option<String>,
    /// What is heard and seen where its player stands as its last use is taken, instead of what
    /// `assets/ui/items.ron` says of every item; `()` for nothing at all.
    #[serde(default)]
    breaks: Option<LyingMoment>,
    /// The light its own player sees by while holding it: red, green and blue, 0 to 15 each, one less for each
    /// block away. An item that places a block has that block's when this is left out. None once worn out.
    #[serde(default)]
    light: Option<[u8; 3]>,
    /// What is seen of it on the body of who wears it, for the others and for its own player. Nothing when left out.
    #[serde(default)]
    worn: WornLook,
    /// The same of one that carries an improvement (`rules/improvements/`), in place of the whole of `worn`. Left out, it is
    /// seen as any other.
    #[serde(default)]
    worn_improved: Option<WornLook>,
}

/// The picture of an item that has gathered some of its power.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DrawnPictureFile {
    /// From how much of its power it is shown, in percent, 0 to 100.
    from: u8,
    /// As `picture` of the item.
    picture: String,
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

/// How a slot shows the block an item places, as it is in the world, seen from above one of its corners, or its model, its
/// head at the upper right, unless this says otherwise.
#[derive(Clone, Copy, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IconPlace {
    /// Degrees about x, y and z, turned about y first, then x, then z, from its side towards +Z seen
    /// straight; `(30, -45, 0)` when left out, `(15, 60, -45)` for a model, whose head is towards +Y and edge towards -Z.
    #[serde(default)]
    pub turn: Option<[f32; 3]>,
    /// Times as large as what fits the slot; 1 when left out.
    #[serde(default)]
    pub size: Option<f32>,
    /// Its side towards +Z alone, as a flat picture. A block made only of slanted sheets always is; a model never.
    #[serde(default)]
    pub flat: bool,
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
    /// The pictures it goes through as it gathers power, each with the percent from which it is shown, in growing order.
    pub by_power: Vec<(u8, String)>,
    /// The picture of one that is improved; `None`: as any other.
    pub improved: Option<String>,
    pub hand: HandPlace,
    /// Over `hand`, for its own player in first person.
    pub first_person: HandPlace,
    /// Of an item drawn as its block or from a model.
    pub icon: IconPlace,
    /// Of a stack that lies in the world.
    pub ground: LyingLook,
    /// The text under its name, by its key in the language files.
    pub words: Option<String>,
    /// The colour of its name, as a code.
    pub name_color: Option<String>,
    /// As its last use is taken; `None`: as every item.
    pub breaks: Option<LyingMoment>,
    /// The light it gives in the hand; `None`: that of the block it places.
    pub light: Option<Emission>,
    /// On the body of who wears it.
    pub worn: WornLook,
    /// The same of one that is improved; `None`: as any other.
    pub worn_improved: Option<WornLook>,
    /// The file that says so, as messages show it.
    pub file: String,
}

impl ItemLook {
    /// Which of [`Self::by_power`] is shown of one that has gathered `power` percent; `None`: what it is drawn from.
    #[must_use]
    pub fn at_power(&self, power: u8) -> Option<usize> {
        let reached = (self.by_power.iter()).take_while(|(from, _)| *from <= power);
        reached.count().checked_sub(1)
    }

    /// Every picture it is drawn from.
    pub fn pictures(&self) -> impl Iterator<Item = &str> {
        let own = match &self.drawn {
            ItemDrawn::Picture(picture) => Some(picture.as_str()),
            ItemDrawn::Model(_) | ItemDrawn::Block => None,
        };
        own.into_iter()
            .chain(self.by_power.iter().map(|(_, picture)| picture.as_str()))
            .chain(self.improved.as_deref())
    }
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
    if read.drawn.len() > MAX_DRAWN_PICTURES
        || !read.drawn.is_sorted_by(|one, next| one.from < next.from)
        || read.drawn.last().is_some_and(|last| last.from > 100)
    {
        return Err(refused(format!(
            "`drawn` takes at most {MAX_DRAWN_PICTURES} pictures, `from` 0 to 100 percent, in growing order"
        )));
    }
    let by_power = (read.drawn.into_iter())
        .map(|one| Ok((one.from, within(one.picture, "png")?)))
        .collect::<Result<Vec<_>, ContentError>>()?;
    let improved = (read.improved)
        .map(|picture| within(picture, "png"))
        .transpose()?;
    for (field, place) in [("hand", read.hand), ("first_person", read.first_person)] {
        check_place(place).map_err(|wrong| refused(format!("`{field}`: {wrong}")))?;
    }
    let icon = read.icon;
    match drawn {
        ItemDrawn::Picture(_) if icon != IconPlace::default() => {
            return Err(refused(
                "an `icon` is of a block or of a `model`: a `picture` is its own".to_owned(),
            ));
        }
        ItemDrawn::Model(_) if icon.flat => {
            return Err(refused(
                "`icon`: `flat` is of a block, a `model` has a `turn`".to_owned(),
            ));
        }
        _ => {}
    }
    let as_held = HandPlace {
        turn: icon.turn,
        offset: None,
        size: icon.size,
    };
    check_place(as_held).map_err(|wrong| refused(format!("`icon`: {wrong}")))?;
    if let Some(words) = read.words.as_ref().filter(|words| !is_text_key(words)) {
        return Err(refused(format!(
            "`words`: `{words}` is no key of the language files, as `{pack}.item.name.words`"
        )));
    }
    if let Some(color) = read.name_color.as_ref().filter(|color| !is_color(color)) {
        return Err(refused(format!(
            "`name_color`: `{color}`: expected `RRGGBB` or `RRGGBBAA`"
        )));
    }
    let mut breaks = read.breaks;
    if let Some(moment) = &mut breaks {
        moment.check(pack, "breaks").map_err(refused)?;
    }
    let light = match read.light {
        None => None,
        Some([red, green, blue]) => {
            let light = Emission::new(red, green, blue);
            Some(light.ok_or_else(|| {
                refused(format!(
                    "a `light` takes three levels, 0 to {MAX_LIGHT_LEVEL}"
                ))
            })?)
        }
    };
    for (field, worn) in [
        ("worn", Some(&read.worn)),
        ("worn_improved", read.worn_improved.as_ref()),
    ] {
        let checked = worn.map_or(Ok(()), WornLook::check);
        checked.map_err(|wrong| refused(format!("`{field}`: {wrong}")))?;
    }
    let ground =
        (read.ground.checked(pack)).map_err(|wrong| refused(format!("`ground`: {wrong}")))?;
    Ok(ItemLook {
        drawn,
        by_power,
        improved,
        hand: read.hand,
        first_person: read.first_person,
        icon,
        ground,
        words: read.words,
        name_color: read.name_color,
        breaks,
        light,
        worn: read.worn,
        worn_improved: read.worn_improved,
        file: file.to_owned(),
    })
}

/// What is out of bounds in `place`, if anything.
fn check_place(place: HandPlace) -> Result<(), String> {
    // `contains` and `<=` are false for what is no number.
    if !(place.turn.iter().flatten()).all(|degrees| degrees.abs() <= 360.0) {
        return Err("a `turn` takes -360 to 360 degrees".to_owned());
    }
    if !(place.offset.iter().flatten()).all(|blocks| blocks.abs() <= FARTHEST) {
        return Err(format!(
            "an `offset` takes -{FARTHEST} to {FARTHEST} blocks"
        ));
    }
    if !(place.size.iter()).all(|size| SIZES.contains(size)) {
        let (least, most) = SIZES.into_inner();
        return Err(format!("a `size` takes {least} to {most}"));
    }
    Ok(())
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
