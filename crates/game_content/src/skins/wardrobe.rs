//! `wardrobes/<name>.ron`: the skin layers and geometry parts a pack adds to a character of another pack,
//! usually the game's (ADR 0043, ADR 0082). Each becomes `pack:name` in that character's definition: a
//! look wears it as any other. Where the pack is not loaded, [`resolve_look`](super::resolve_look) puts
//! the character's own layer in the place of a layer, and nothing in that of a part.
//!
//! In neither the content hash nor the registry snapshot, as the character itself: a server resolves
//! looks with those of its world, a client draws with those of its own files.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use super::validate::{check_part, check_part_on, check_path, is_look_name};
use super::{GeometryPart, MAX_LOOK_NAME_BYTES, SkinLayer, SkinsDef};
use crate::{ContentError, LoadError, blocks::pack_set, file_stem, pack::PackManifest};

/// The most layers a character may have, those added to it included: what every graphics card holds
/// in one texture array.
pub const MAX_CHARACTER_LAYERS: usize = 256;
/// The most geometry parts a character may have, those added to it included.
pub const MAX_CHARACTER_PARTS: usize = 256;
/// The most bytes one wardrobe file may have, checked before it is parsed.
pub const MAX_WARDROBE_FILE_BYTES: usize = 64 * 1024;

/// One pack's `wardrobes/` folder as the caller read it.
#[derive(Clone, Copy, Debug)]
pub struct WardrobePack<'a, S> {
    /// The pack's folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `(file name, contents)`.
    pub files: &'a [(S, S)],
}

/// Contents of a `wardrobes/<name>.ron` file: layers for the skin of a character of another pack, and
/// parts hung from its bones.
///
/// ```ron
/// // content/mymod/wardrobes/player.ron
/// (
///     character: "mygame:player",
///     layers: {
///         "hair/long": (category: "hair", shape: "slim", image: "skins/hair/long.png"),
///     },
///     parts: {
///         "wings/bat": (
///             slot: "back",
///             model: "models/wings/bat.glb",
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
    /// all. Its category is one of the character's, but none its shape's body wears; its image is of
    /// this pack.
    #[serde(default)]
    pub layers: BTreeMap<String, SkinLayer>,
    /// Name -> geometry part, named as a layer is. Its model is of this pack; what it hangs from and
    /// hides is the character's.
    #[serde(default)]
    pub parts: BTreeMap<String, GeometryPart>,
}

/// The pack that added the layer or the part `id`; `None` for one of the character's own file. Its image
/// or its model is in that pack's folder.
#[must_use]
pub fn added_by(id: &str) -> Option<&str> {
    id.split_once(':').map(|(pack, _)| pack)
}

/// Adds to `def`, the character `character` (`pack:name`), what the wardrobes of `packs` bring to it.
/// Every error is collected, and `def` is left as it was when there is one.
///
/// `characters` are all those a file may be about: a game built on another has the characters of both.
/// A file about another one than `character` is checked for all that does not need its definition.
pub fn add_wardrobes<S: AsRef<str>>(
    def: &mut SkinsDef,
    character: &str,
    characters: &BTreeSet<String>,
    packs: &[WardrobePack<'_, S>],
) -> Result<(), LoadError> {
    let manifests: Vec<_> = packs.iter().map(|pack| pack.manifest.clone()).collect();
    let mut errors = Vec::new();
    let mut layers = BTreeMap::new();
    let mut parts = BTreeMap::new();
    for pack in packs {
        let id = pack.manifest.id.as_str();
        let needs = pack_set(&manifests, [id]);
        // What it gave each character: two of its files may not give one the same name.
        let mut names = BTreeSet::new();
        let mut name_problems = |what: &'static str, character: &str, name: &str| {
            let first = names.insert((what, character.to_owned(), name.to_owned()));
            let twice = || format!("this pack already gives that character a {what} of that name");
            [
                check_name(what, name, &format!("{id}:{name}")).err(),
                (!first).then(twice),
            ]
        };
        for (file_name, text) in pack.files {
            let (file_name, text) = (file_name.as_ref(), text.as_ref());
            let file = format!("{}/wardrobes/{file_name}", pack.dir);
            let read = match read(&file, file_name, text) {
                Ok(read) => read,
                Err(error) => {
                    errors.push(error);
                    continue;
                }
            };
            if let Err(message) = about(&read.character, characters, &needs) {
                errors.push(error_at(&file, message));
                continue;
            }
            let worn_by = (read.character == character).then_some(&*def);
            for (name, layer) in read.layers {
                let at = format!("{file}: layers.{name}");
                check_path(&mut errors, format!("{at}.image"), &layer.image, ".png");
                let problems = name_problems("layer", &read.character, &name)
                    .into_iter()
                    .chain([worn_by.and_then(|def| check_place(def, &layer).err())]);
                errors.extend(problems.flatten().map(|message| error_at(&at, message)));
                if worn_by.is_some() {
                    layers.insert(format!("{id}:{name}"), layer);
                }
            }
            for (name, part) in read.parts {
                let at = format!("{file}: parts.{name}");
                let problems = name_problems("part", &read.character, &name);
                let problems = problems.into_iter().flatten();
                errors.extend(problems.map(|message| error_at(&at, message)));
                check_part(&mut errors, &at, &part);
                if let Some(def) = worn_by {
                    check_part_on(&mut errors, def, &at, &part);
                    parts.insert(format!("{id}:{name}"), part);
                }
            }
        }
    }
    for (what, count, most) in [
        (
            "layers",
            def.layers.len() + layers.len(),
            MAX_CHARACTER_LAYERS,
        ),
        ("parts", def.parts.len() + parts.len(), MAX_CHARACTER_PARTS),
    ] {
        if count > most {
            let message = format!("{count} {what} with those of the packs, at most {most}");
            errors.push(error_at(&format!("character `{character}`"), message));
        }
    }
    if errors.is_empty() {
        def.layers.extend(layers);
        def.parts.extend(parts);
        Ok(())
    } else {
        Err(LoadError::Invalid(errors))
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

/// Whether a look of `def` can wear `layer`.
fn check_place(def: &SkinsDef, layer: &SkinLayer) -> Result<(), String> {
    let (category, shape) = (&layer.category, &layer.shape);
    if !def.categories.contains(category) {
        return Err(format!("the character has no category `{category}`"));
    }
    let Some(body) = def.shapes.get(shape).map(|shape| &shape.body) else {
        return Err(format!("the character has no body shape `{shape}`"));
    };
    if body.contains_key(category) {
        return Err(format!(
            "`{category}` is the body of the shape `{shape}`: no look changes it"
        ));
    }
    Ok(())
}
