//! What several packs may write of one sky: which file a name leads to, and who fills each slot.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::registry::{MAX_BLOCK_NAME_LEN, is_valid_name};
use serde::de::{DeserializeOwned, Deserializer, Error as _, MapAccess, Visitor};

use super::MAX_SKY_FILE_BYTES;
use crate::pack::{PackManifest, pack_set};
use crate::{ContentError, file_stem, parse_ron_with};

/// One pack's `skies/` or `assets/skies/` folder: the pack's own as messages show it, and its files,
/// `(file name, contents)`.
#[derive(Clone, Copy, Debug)]
pub struct SkyPack<'a, S> {
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    pub files: &'a [(S, S)],
}

/// A file read, and whose it is.
pub(super) struct Written<F> {
    /// `pack:stem`.
    pub name: String,
    /// Its path as messages show it.
    pub file: String,
    /// Its text, to say the line of a name.
    pub text: String,
    pub pack: String,
    /// The packs its own needs, itself among them.
    pub needs: BTreeSet<String>,
    pub read: F,
}

/// What a sky's file is, whichever its kind.
pub(super) trait Extends: DeserializeOwned {
    /// The sky it adds to; `None`: it is one.
    fn extends(&self) -> Option<&str>;
}

/// The files of `folder` of every pack.
pub(super) struct Files<F> {
    /// The skies, by name.
    pub skies: BTreeMap<String, Written<F>>,
    /// Those that add to one, a pack after those it depends on.
    pub additions: Vec<Written<F>>,
    /// The names of the files that could not be read: what names them is not at fault.
    pub broken: BTreeSet<String>,
}

pub(super) fn problem(at: &str, message: impl Into<String>) -> ContentError {
    ContentError::Sky {
        at: at.to_owned(),
        message: message.into(),
    }
}

impl<F: Extends> Files<F> {
    pub fn read<S: AsRef<str>>(
        packs: &[SkyPack<'_, S>],
        folder: &str,
        errors: &mut Vec<ContentError>,
    ) -> Self {
        let manifests: Vec<PackManifest> = packs.iter().map(|pack| pack.manifest.clone()).collect();
        let mut ordered: Vec<(BTreeSet<String>, &SkyPack<'_, S>)> = packs
            .iter()
            .map(|pack| (pack_set(&manifests, [pack.manifest.id.as_str()]), pack))
            .collect();
        ordered.sort_by_key(|(needs, pack)| (needs.len(), pack.manifest.id.as_str()));
        let mut files = Self {
            skies: BTreeMap::new(),
            additions: Vec::new(),
            broken: BTreeSet::new(),
        };
        for (needs, pack) in ordered {
            for (file_name, text) in pack.files {
                let (file_name, text) = (file_name.as_ref(), text.as_ref());
                let file = format!("{}/{folder}/{file_name}", pack.dir);
                let Some(stem) = file_stem(file_name, "ron") else {
                    errors.push(ContentError::InvalidFileName {
                        file,
                        extension: "ron",
                    });
                    continue;
                };
                let name = format!("{}:{stem}", pack.manifest.id);
                match parse::<F>(&file, text, &name) {
                    Ok(read) => files.take(Written {
                        name,
                        file,
                        text: text.to_owned(),
                        pack: pack.manifest.id.clone(),
                        needs: needs.clone(),
                        read,
                    }),
                    Err(error) => {
                        errors.push(error);
                        files.broken.insert(name);
                    }
                }
            }
        }
        files
    }

    fn take(&mut self, written: Written<F>) {
        if written.read.extends().is_some() {
            self.additions.push(written);
        } else {
            self.skies.insert(written.name.clone(), written);
        }
    }

    /// The sky that `addition` adds to, or why it cannot.
    pub fn sky_of(&self, addition: &Written<F>) -> Result<String, Option<ContentError>> {
        let sky = addition.read.extends().unwrap_or_default();
        let refused = |message: String| {
            Err(Some(problem(
                &addition.file,
                format!("`extends: \"{sky}\"`: {message}"),
            )))
        };
        let pack = sky.split(':').next().unwrap_or_default();
        if !is_valid_name(sky) {
            refused("expected the name of a sky, `pack:name`".to_owned())
        } else if !addition.needs.contains(pack) {
            refused(format!(
                "pack `{}` does not depend on `{pack}`",
                addition.pack
            ))
        } else if self.skies.contains_key(sky) {
            Ok(sky.to_owned())
        } else if self.broken.contains(sky) {
            Err(None)
        } else if self.additions.iter().any(|other| other.name == sky) {
            refused("this file adds to a sky itself: name that sky".to_owned())
        } else {
            refused("no loaded pack has this sky".to_owned())
        }
    }
}

fn parse<F: Extends>(file: &str, text: &str, name: &str) -> Result<F, ContentError> {
    if text.len() > MAX_SKY_FILE_BYTES {
        let message = format!("{} bytes, at most {MAX_SKY_FILE_BYTES}", text.len());
        return Err(problem(file, message));
    }
    if name.len() > MAX_BLOCK_NAME_LEN {
        let message = format!("`{name}` is past {MAX_BLOCK_NAME_LEN} bytes");
        return Err(problem(file, message));
    }
    // `implicit_some`: a file writes `cold_above: 180`, not `Some(180)`.
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    parse_ron_with(&options, text).map_err(|error| ContentError::Parse {
        file: file.to_owned(),
        error,
    })
}

impl<F> Written<F> {
    /// Where `what` is, in the file: the line of the first `"name"` it writes, for an entry with one.
    pub fn at(&self, what: &str, name: Option<&str>) -> String {
        let line = name.and_then(|name| crate::line_of(&self.text, &format!("\"{name}\"")));
        match (line, name) {
            (Some(line), Some(name)) => format!("{}:{line}: {what} `{name}`", self.file),
            (None, Some(name)) => format!("{}: {what} `{name}`", self.file),
            _ => format!("{}: {what}", self.file),
        }
    }

    /// Puts `value` in `slot`: over the entry of a pack this one depends on, else refused.
    pub fn fill<T>(
        &self,
        slot: &mut Option<Slot<T>>,
        at: String,
        value: T,
        errors: &mut Vec<ContentError>,
    ) {
        if let Some(before) = slot.take()
            && (before.pack == self.pack || !self.needs.contains(&before.pack))
        {
            let message = format!(
                "already said by {}: only a pack that depends on `{}` replaces it",
                before.at, before.pack
            );
            errors.push(problem(&at, message));
        }
        *slot = Some(Slot {
            pack: self.pack.clone(),
            at,
            value,
        });
    }

    /// [`Self::fill`], among the entries with a name.
    pub fn fill_named<T>(
        &self,
        slots: &mut BTreeMap<String, Slot<T>>,
        name: &str,
        at: String,
        value: T,
        errors: &mut Vec<ContentError>,
    ) {
        let mut slot = slots.remove(name);
        self.fill(&mut slot, at, value, errors);
        slots.extend(slot.map(|slot| (name.to_owned(), slot)));
    }
}

/// An entry of a sky, and who wrote it.
#[derive(Clone, Debug)]
pub(super) struct Slot<T> {
    pub pack: String,
    pub at: String,
    pub value: T,
}

/// Reads entries by name; one written twice is an error, where a map would keep the last.
pub(super) fn unique_names<'de, D, T>(deserializer: D) -> Result<BTreeMap<String, T>, D::Error>
where
    D: Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    struct Named<T>(std::marker::PhantomData<T>);
    impl<'de, T: serde::Deserialize<'de>> Visitor<'de> for Named<T> {
        type Value = BTreeMap<String, T>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("entries by name")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut entries = BTreeMap::new();
            while let Some((name, entry)) = map.next_entry::<String, T>()? {
                if entries.contains_key(&name) {
                    return Err(A::Error::custom(format!("`{name}` is written twice")));
                }
                entries.insert(name, entry);
            }
            Ok(entries)
        }
    }
    deserializer.deserialize_map(Named(std::marker::PhantomData))
}
