//! What the slots where a player wears things (`crate::worn`) show while nothing is in them: a pack's
//! `assets/ui/worn_slots.ron`. For its own slots, or for those of a pack read before it. A look: neither in the content hash nor sent.
//!
//! The name of a slot is a text of the language files, `mymod.slot.finger` for `mymod:finger`.

use std::collections::BTreeMap;

use game_voxel::registry::{is_valid_name, is_valid_name_part};
use serde::Deserialize;

use crate::pack::PackManifest;
use crate::{ContentError, LoadError, parse_ron_with};

/// The most bytes one `assets/ui/worn_slots.ron` may have, checked before it is parsed.
pub const MAX_WORN_LOOKS_FILE_BYTES: usize = 16 * 1024;

/// Contents of a pack's `assets/ui/worn_slots.ron`.
///
/// ```ron
/// // content/mymod/assets/ui/worn_slots.ron, with content/mymod/assets/textures/gui/slot_finger.png
/// (slots: {"mymod:finger": (picture: "slot_finger")})
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WornSlotLooks {
    /// By slot, `pack:name` (files of `player/worn_slots/`). What a pack says of one takes the place of what the packs read
    /// before it said.
    pub slots: BTreeMap<String, WornSlotLook>,
}

/// How one slot looks.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WornSlotLook {
    /// What an empty one shows, where a stack would be: a texture as the screens name theirs, `name` for this pack's
    /// `assets/textures/gui/name.png`, or `pack:name`.
    pub picture: String,
}

/// What `files` say, each the `assets/ui/worn_slots.ron` of a pack, its folder as messages show it, in the order the
/// packs are read; every error collected. The pictures are named with their pack.
pub fn load_worn_looks<'a>(
    files: impl IntoIterator<Item = (&'a str, &'a PackManifest, &'a str)>,
) -> Result<WornSlotLooks, LoadError> {
    let mut looks = WornSlotLooks::default();
    let mut errors = Vec::new();
    for (dir, manifest, text) in files {
        match read(
            &manifest.id,
            &format!("{dir}/assets/ui/worn_slots.ron"),
            text,
        ) {
            Ok(file) => looks.slots.extend(file.slots),
            Err(error) => errors.push(error),
        }
    }
    if errors.is_empty() {
        Ok(looks)
    } else {
        Err(LoadError::Invalid(errors))
    }
}

fn read(pack: &str, at: &str, text: &str) -> Result<WornSlotLooks, ContentError> {
    let refused = |message: String| ContentError::ItemLook {
        at: at.to_owned(),
        message,
    };
    if text.len() > MAX_WORN_LOOKS_FILE_BYTES {
        let count = text.len();
        return Err(refused(format!(
            "{count} bytes, at most {MAX_WORN_LOOKS_FILE_BYTES}"
        )));
    }
    let mut file: WornSlotLooks =
        parse_ron_with(&ron::Options::default(), text).map_err(|error| ContentError::Parse {
            file: at.to_owned(),
            error,
        })?;
    for (slot, look) in &mut file.slots {
        if !is_valid_name(slot) {
            return Err(refused(format!("`{slot}`: a slot is `pack:name`")));
        }
        if is_valid_name_part(&look.picture) {
            look.picture = format!("{pack}:{}", look.picture);
        } else if !is_valid_name(&look.picture) {
            return Err(refused(format!(
                "`{slot}`: `{}`: a texture is `name` or `pack:name`",
                look.picture
            )));
        }
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::parse_manifest;

    fn load(files: &[(&str, &str)]) -> Result<WornSlotLooks, String> {
        let manifests: Vec<_> = (files.iter())
            .map(|(id, _)| {
                parse_manifest(&format!(
                    r#"(id: "{id}", version: "0.1.0", api_version: 1)"#
                ))
                .unwrap()
            })
            .collect();
        let read = (files.iter().zip(&manifests)).map(|((id, text), pack)| (*id, pack, *text));
        load_worn_looks(read).map_err(|error| match error {
            LoadError::Invalid(errors) => errors.iter().map(|error| format!("{error}\n")).collect(),
            other => panic!("{other:?}"),
        })
    }

    #[test]
    fn the_last_pack_that_speaks_of_a_slot_is_heard_and_names_its_own_pictures() {
        let own = r#"(slots: {"a:finger": (picture: "ring"), "a:head": (picture: "hat")})"#;
        let over = r#"(slots: {"a:finger": (picture: "band"), "b:back": (picture: "a:cape")})"#;
        let looks = load(&[("a", own), ("b", over)]).unwrap();
        let said: Vec<_> = (looks.slots.iter())
            .map(|(slot, look)| (slot.as_str(), look.picture.as_str()))
            .collect();
        assert_eq!(
            said,
            [
                ("a:finger", "b:band"),
                ("a:head", "a:hat"),
                ("b:back", "a:cape")
            ]
        );
        assert_eq!(load(&[]), Ok(WornSlotLooks::default()));
    }

    #[test]
    fn what_names_nothing_is_refused_with_its_file() {
        for (text, expected) in [
            (r#"(slots: {"finger": (picture: "ring")})"#, "`finger`"),
            (r#"(slots: {"a:finger": (picture: "../x")})"#, "`../x`"),
            (r#"(slots: {"a:finger": (picture: "Ring")})"#, "`Ring`"),
            (r#"(slots: {"a:finger": ()})"#, "picture"),
            (r#"(slot: {})"#, "slot"),
        ] {
            let said = load(&[("a", text)]).unwrap_err();
            assert!(said.contains(expected), "{text}: {said}");
            assert!(said.contains("a/assets/ui/worn_slots.ron"), "{said}");
        }
        let long = " ".repeat(MAX_WORN_LOOKS_FILE_BYTES + 1);
        assert!(load(&[("a", &long)]).unwrap_err().contains("at most"));
    }
}
