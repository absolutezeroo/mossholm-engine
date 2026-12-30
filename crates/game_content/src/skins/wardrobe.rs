//! `player/wardrobes/<name>.ron`: the skin layers, geometry parts, layer categories, colours and body shapes a pack
//! adds to a character of another pack, usually the game's (ADR 0043, ADR 0082). Each becomes `pack:name` in that
//! character's definition: a look wears it as any other. Where the pack is not loaded, [`resolve_look`](super::resolve_look) puts
//! the character's own layer in the place of a layer, and nothing in that of a part.
//!
//! In neither the content hash nor the registry snapshot, as the character itself: a server resolves
//! looks with those of its world, a client draws with those of its own files.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use super::validate::{
    check_body, check_codes, check_palette, check_part, check_part_on, check_path, check_shape,
    is_look_name,
};
use super::{BodyShape, GeometryPart, MAX_LOOK_NAME_BYTES, MAX_RAMPS, SkinLayer, SkinsDef};
use crate::pack::{PackManifest, pack_set};
use crate::{ContentError, LoadError, file_stem};

/// The most layers a character may have, those added to it included: what every graphics card holds
/// in one texture array.
pub const MAX_CHARACTER_LAYERS: usize = 256;
/// The most geometry parts a character may have, those added to it included.
pub const MAX_CHARACTER_PARTS: usize = 256;
/// The most body shapes a character may have, those added to it included: each is a model and a texture
/// array loaded with the world.
pub const MAX_CHARACTER_SHAPES: usize = 16;
/// The most layer categories a character may have, those added to it included.
pub const MAX_CHARACTER_CATEGORIES: usize = 64;
/// The most channels a character may have, those added to it included: a look's row on the graphics card
/// has a place for each. A look names the colours of [`MAX_TINT_CHANNELS`](super::MAX_TINT_CHANNELS) of them.
pub const MAX_CHARACTER_CHANNELS: usize = 48;
/// The most ramps the palettes of a character and its fixed ramps may have together: they are the rows
/// of one texture.
pub const MAX_CHARACTER_RAMPS: usize = 2048;
/// The most bytes one wardrobe file may have, checked before it is parsed.
pub const MAX_WARDROBE_FILE_BYTES: usize = 64 * 1024;

/// One pack's `player/wardrobes/` folder as the caller read it.
#[derive(Clone, Copy, Debug)]
pub struct WardrobePack<'a, S> {
    /// The pack's folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `(file name, contents)`.
    pub files: &'a [(S, S)],
}

/// Contents of a `player/wardrobes/<name>.ron` file: layers for the skin of a character of another pack, the
/// categories and colours they need, parts hung from its bones, and other bodies.
///
/// What a pack adds is named with its pack before, `mymod:gloves`, here too: a name without one is of the
/// character's own file.
///
/// ```ron
/// // content/mymod/player/wardrobes/player.ron
/// (
///     character: "mygame:player",
///     layers: {
///         "hair/long": (category: "hair", shape: "slim", image: "assets/skins/hair/long.png"),
///         "gloves/neon": (
///             category: "mymod:gloves",
///             shape: "slim",
///             image: "assets/skins/gloves/neon.png",
///             codes: ["cloth_a", "mymod:glow"],
///         ),
///     },
///     categories: {"gloves": (over: "torso")},
///     channels: {"glow": [["#0a3a30", "#0f5a48", "#147a60", "#1a9a7a", "#20ba94", "#40d8b0", "#70f0cc", "#b0ffe8"]]},
///     palettes: {"hair": [["#4a1034", "#6a184a", "#8a2060", "#aa2c78", "#ca3c90", "#e458a8", "#f480c0", "#ffb0dc"]]},
///     parts: {
///         "wings/bat": (
///             slot: "back",
///             model: "assets/models/wings/bat.glb",
///             attach: "back_slot",
///             plays: { idle: (clip: "fold"), fly: (clip: "flap") },
///         ),
///     },
/// )
/// ```
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WardrobeFile {
    /// The character that may wear them, `pack:name`: one of a pack this one depends on.
    pub character: String,
    /// Name -> layer. A look names it with its pack before, `mymod:hair/long`, 32 bytes at most in
    /// all. Its category is one of the character's or of a pack's, but none its shape's body wears; its
    /// image is of this pack.
    #[serde(default)]
    pub layers: BTreeMap<String, SkinLayer>,
    /// Name -> layer category, for what the character has no place for: gloves, a scarf, a tattoo.
    #[serde(default)]
    pub categories: BTreeMap<String, AddedCategory>,
    /// Name -> the ramps a player picks from for a channel of its own, which layers paint with through
    /// their `codes`. A look that does not name it has the first.
    #[serde(default)]
    pub channels: BTreeMap<String, Vec<Vec<String>>>,
    /// A channel of the character -> more ramps to pick from for it. A look names one by the pack:
    /// `colors: {"mymod:hair": 0}`; without the pack it has its colour of the character's own.
    #[serde(default)]
    pub palettes: BTreeMap<String, Vec<Vec<String>>>,
    /// Name -> geometry part, named as a layer is. Its model is of this pack; what it hangs from and
    /// hides is the character's.
    #[serde(default)]
    pub parts: BTreeMap<String, GeometryPart>,
    /// Name -> body shape: another body on the character's bones, which every clip plays on. Its model is
    /// of this pack; the layers of its `body` are of this pack too, named `mymod:...`, laid out for it.
    #[serde(default)]
    pub shapes: BTreeMap<String, BodyShape>,
}

/// A layer category a pack adds to a character.
#[derive(Clone, PartialEq, Eq, Default, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddedCategory {
    /// The category of the character's own its layers are drawn right over; without it, over them all.
    #[serde(default)]
    pub over: Option<String>,
}

/// The pack that added `id` to a character: a layer, a part, a category or a colour. `None` for what is of
/// the character's own file. The image of a layer or the model of a part is in that pack's folder.
#[must_use]
pub fn added_by(id: &str) -> Option<&str> {
    id.split_once(':').map(|(pack, _)| pack)
}

/// A wardrobe file read, of the pack `pack`.
struct Opened<'a> {
    pack: &'a str,
    /// That pack and those it depends on, directly or not.
    needs: BTreeSet<String>,
    /// As messages show it.
    file: String,
    says: WardrobeFile,
}

/// Adds to `def`, the character `character` (`pack:name`), what the wardrobes of `packs` bring to it, in
/// the order of `packs`. Every error is collected, and `def` is left as it was when there is one.
///
/// `characters` are all those a file may be about: a game built on another has the characters of both.
/// A file about another one than `character` is checked for all that does not need its definition.
pub fn add_wardrobes<S: AsRef<str>>(
    def: &mut SkinsDef,
    character: &str,
    characters: &BTreeSet<String>,
    packs: &[WardrobePack<'_, S>],
) -> Result<(), LoadError> {
    let mut errors = Vec::new();
    let opened = open_all(&mut errors, characters, packs);
    let mut dressed = def.clone();
    // What a pack gave each character: two of its files may not give one the same name.
    let mut names = BTreeSet::new();
    let mut check_names = |errors: &mut Vec<_>, from: &Opened<'_>, what, name: &String| {
        let id = format!("{}:{name}", from.pack);
        let first = names.insert((what, from.says.character.clone(), id.clone()));
        let twice = || format!("this pack already gives that character a {what} of that name");
        let problems = [check_name(what, name, &id).err(), (!first).then(twice)];
        let at = format!("{}: {what} `{name}`", from.file);
        errors.extend((problems.into_iter().flatten()).map(|message| error_at(&at, message)));
        id
    };

    // Shapes, categories and colours first: the layers and parts of any pack may name them.
    for from in &opened {
        let own = from.says.character == character;
        for (name, shape) in &from.says.shapes {
            let id = check_names(&mut errors, from, "shape", name);
            check_shape(&mut errors, &format!("{}: shapes.{name}", from.file), shape);
            if own {
                dressed.shapes.insert(id, shape.clone());
            }
        }
        for (name, category) in &from.says.categories {
            let id = check_names(&mut errors, from, "category", name);
            if own {
                let over = category.over.as_ref();
                if let Some(over) = over.filter(|over| !def.categories.contains(over)) {
                    let at = format!("{}: categories.{name}", from.file);
                    let message = format!("the character has no category `{over}` of its own");
                    errors.push(error_at(&at, message));
                }
                put_over(&mut dressed.categories, id, over);
            }
        }
        for (name, ramps) in &from.says.channels {
            let at = format!("{}: channels.{name}", from.file);
            let id = check_names(&mut errors, from, "channel", name);
            check_palette(&mut errors, &at, ramps);
            if own {
                if def.channel_code(name).is_some() {
                    let message = format!(
                        "the character has a colour `{name}`: more ramps for it go in `palettes`"
                    );
                    errors.push(error_at(&at, message));
                }
                dressed.channels.push(id.clone());
                dressed.palettes.insert(id, ramps.clone());
            }
        }
        for (name, ramps) in &from.says.palettes {
            let at = format!("{}: palettes.{name}", from.file);
            let id = check_names(&mut errors, from, "palette", name);
            check_palette(&mut errors, &at, ramps);
            if own {
                if !def.channels.contains(name) {
                    let message = format!(
                        "the character has no channel `{name}`: a new one goes in `channels`"
                    );
                    errors.push(error_at(&at, message));
                }
                dressed.palettes.insert(id, ramps.clone());
            }
        }
    }

    for from in &opened {
        let worn = from.says.character == character;
        for (name, layer) in &from.says.layers {
            let at = format!("{}: layers.{name}", from.file);
            let id = check_names(&mut errors, from, "layer", name);
            check_path(&mut errors, format!("{at}.image"), &layer.image, ".png");
            if worn {
                let names = [&layer.category, &layer.shape].into_iter();
                check_needs(&mut errors, &at, &from.needs, names.chain(&layer.codes));
                if let Err(message) = check_place(&dressed, &id, layer) {
                    errors.push(error_at(&at, message));
                }
                check_codes(&mut errors, &dressed, &at, layer);
                dressed.layers.insert(id, layer.clone());
            }
        }
        for (name, part) in &from.says.parts {
            let at = format!("{}: parts.{name}", from.file);
            let id = check_names(&mut errors, from, "part", name);
            check_part(&mut errors, &at, part);
            if worn {
                check_needs(&mut errors, &at, &from.needs, &part.hides);
                check_part_on(&mut errors, &dressed, &at, part);
                dressed.parts.insert(id, part.clone());
            }
        }
    }
    // The bodies last: their layers are there.
    for from in opened
        .iter()
        .filter(|from| from.says.character == character)
    {
        for (name, shape) in &from.says.shapes {
            let (at, id) = (
                format!("{}: shapes.{name}", from.file),
                format!("{}:{name}", from.pack),
            );
            let names = shape.body.iter().flat_map(|(at, layer)| [at, layer]);
            check_needs(&mut errors, &at, &from.needs, names);
            check_body(&mut errors, &dressed, &at, &id, shape);
        }
    }
    check_counts(&mut errors, character, &dressed);
    if errors.is_empty() {
        *def = dressed;
        Ok(())
    } else {
        Err(LoadError::Invalid(errors))
    }
}

/// The files of `packs` that can be read and are about one of `characters` that their pack may dress.
fn open_all<'a, S: AsRef<str>>(
    errors: &mut Vec<ContentError>,
    characters: &BTreeSet<String>,
    packs: &[WardrobePack<'a, S>],
) -> Vec<Opened<'a>> {
    let manifests: Vec<_> = packs.iter().map(|pack| pack.manifest.clone()).collect();
    let mut opened = Vec::new();
    for pack in packs {
        let id = pack.manifest.id.as_str();
        let needs = pack_set(&manifests, [id]);
        for (file_name, text) in pack.files {
            let (file_name, text) = (file_name.as_ref(), text.as_ref());
            let file = format!("{}/player/wardrobes/{file_name}", pack.dir);
            let says = match read(&file, file_name, text) {
                Ok(says) => says,
                Err(error) => {
                    errors.push(error);
                    continue;
                }
            };
            match about(&says.character, characters, &needs) {
                Ok(()) => opened.push(Opened {
                    pack: id,
                    needs: needs.clone(),
                    file,
                    says,
                }),
                Err(message) => errors.push(error_at(&file, message)),
            }
        }
    }
    opened
}

/// Puts the category `id` right over `over`, or over all of them, and over those packs put there before.
fn put_over(categories: &mut Vec<String>, id: String, over: Option<&String>) {
    let below = over.and_then(|over| categories.iter().position(|category| category == over));
    let at = below.map_or(categories.len(), |below| {
        let above = categories.iter().skip(below + 1);
        let added = above.take_while(|category| added_by(category).is_some());
        below + 1 + added.count()
    });
    categories.insert(at, id);
}

/// What every pack shares of one character.
fn check_counts(errors: &mut Vec<ContentError>, character: &str, def: &SkinsDef) {
    let ramps = def.fixed.len() + def.palettes.values().map(Vec::len).sum::<usize>();
    for (what, count, most) in [
        ("layers", def.layers.len(), MAX_CHARACTER_LAYERS),
        ("body shapes", def.shapes.len(), MAX_CHARACTER_SHAPES),
        ("parts", def.parts.len(), MAX_CHARACTER_PARTS),
        ("categories", def.categories.len(), MAX_CHARACTER_CATEGORIES),
        ("channels", def.channels.len(), MAX_CHARACTER_CHANNELS),
        ("channels and fixed ramps", def.ramp_count(), MAX_RAMPS),
        ("ramps", ramps, MAX_CHARACTER_RAMPS),
    ] {
        if count > most {
            let message = format!("{count} {what} with those of the packs, at most {most}");
            errors.push(error_at(&format!("character `{character}`"), message));
        }
    }
}

fn error_at(at: &str, message: String) -> ContentError {
    ContentError::Wardrobe {
        at: at.to_owned(),
        message,
    }
}

fn read(file: &str, file_name: &str, text: &str) -> Result<WardrobeFile, ContentError> {
    if file_stem(file_name, "ron").is_none() {
        return Err(ContentError::InvalidFileName {
            file: file.to_owned(),
            extension: "ron",
        });
    }
    if text.len() > MAX_WARDROBE_FILE_BYTES {
        let message = format!("{} bytes, at most {MAX_WARDROBE_FILE_BYTES}", text.len());
        return Err(error_at(file, message));
    }
    super::parse(text).map_err(|error| ContentError::Parse {
        file: file.to_owned(),
        error,
    })
}

/// Whether a pack that depends on `needs`, itself included, may dress `character`.
fn about(
    character: &str,
    characters: &BTreeSet<String>,
    needs: &BTreeSet<String>,
) -> Result<(), String> {
    if !characters.contains(character) {
        return Err(format!("unknown character `{character}`"));
    }
    let pack = added_by(character).unwrap_or_default();
    if !needs.contains(pack) {
        return Err(format!(
            "`{character}` is of a pack this one does not depend on"
        ));
    }
    Ok(())
}

/// The name in the file, then `id`, the whole one a look carries.
fn check_name(what: &str, name: &str, id: &str) -> Result<(), String> {
    if !is_look_name(name) {
        return Err(format!(
            "a {what}'s name is 1 to {MAX_LOOK_NAME_BYTES} bytes of `[a-z0-9_/]`"
        ));
    }
    if id.len() > MAX_LOOK_NAME_BYTES {
        return Err(format!(
            "a look names it `{id}`, {} bytes, at most {MAX_LOOK_NAME_BYTES}",
            id.len()
        ));
    }
    Ok(())
}

/// None of `names` is of a pack that the one that says them, whose needs are `needs`, does not depend on:
/// without it, the name would be unknown.
fn check_needs<'a>(
    errors: &mut Vec<ContentError>,
    at: &str,
    needs: &BTreeSet<String>,
    names: impl IntoIterator<Item = &'a String>,
) {
    let foreign = |name: &&String| added_by(name).is_some_and(|pack| !needs.contains(pack));
    for name in names.into_iter().filter(foreign) {
        let message = format!("`{name}` is of a pack this one does not depend on");
        errors.push(error_at(at, message));
    }
}

/// Whether a look of `def` can wear `layer`, its layer `id`.
fn check_place(def: &SkinsDef, id: &str, layer: &SkinLayer) -> Result<(), String> {
    let (category, shape) = (&layer.category, &layer.shape);
    if !def.categories.contains(category) {
        return Err(format!("the character has no category `{category}`"));
    }
    let Some(body) = def.shapes.get(shape).map(|shape| &shape.body) else {
        return Err(format!("the character has no body shape `{shape}`"));
    };
    if body.get(category).is_some_and(|own| own != id) {
        return Err(format!(
            "`{category}` is the body of the shape `{shape}`: no look changes it"
        ));
    }
    Ok(())
}
