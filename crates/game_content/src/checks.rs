//! What the readers of a pack's looks share: one entry checked field by field ([`Checks`]), and what takes
//! the place of something of another pack ([`replaced`]).

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use game_voxel::registry::is_valid_name;

use crate::between::Between;
use crate::pack::ENGINE_PACK_ID;
use crate::{ContentError, file_stem, parse_hex_color};

/// `name`, or `pack:name`, whole; why not if it is none, or of a pack that `pack` does not need.
pub(crate) fn whole_name(
    name: &str,
    pack: &str,
    needs: &BTreeSet<String>,
) -> Result<String, String> {
    let whole = if name.contains(':') {
        name.to_owned()
    } else {
        format!("{pack}:{name}")
    };
    if !is_valid_name(&whole) {
        return Err(format!("`{name}`: expected `name` or `pack:name`"));
    }
    let of = whole.split(':').next().unwrap_or_default();
    if of != ENGINE_PACK_ID && !needs.contains(of) {
        return Err(format!("`{name}`: pack `{pack}` does not depend on `{of}`"));
    }
    Ok(whole)
}

/// Each of `files` of `folder` that is named as it should be: its name without `.ron`, the file as messages
/// show it, and its text.
pub(crate) fn named_files<'a, S: AsRef<str>>(
    folder: &str,
    files: &'a [(S, S)],
    errors: &mut Vec<ContentError>,
) -> Vec<(&'a str, String, &'a str)> {
    let mut named = Vec::with_capacity(files.len());
    for (file_name, text) in files {
        let file_name = file_name.as_ref();
        let file = format!("{folder}/{file_name}");
        match file_stem(file_name, "ron") {
            Some(stem) => named.push((stem, file, text.as_ref())),
            None => errors.push(ContentError::InvalidFileName {
                file,
                extension: "ron",
            }),
        }
    }
    named
}

/// Where an entry is, and the errors found so far.
pub(crate) struct Checks<'a> {
    pub at: String,
    pub pack: &'a str,
    pub needs: &'a BTreeSet<String>,
    pub errors: &'a mut Vec<ContentError>,
    /// The error of what is being read, at a place, with a message.
    pub problem: fn(&str, String) -> ContentError,
}

impl Checks<'_> {
    pub fn refuse(&mut self, message: String) {
        self.errors.push((self.problem)(&self.at, message));
    }

    /// `value` if it is in `range`, else an error and the range's start.
    pub fn within(&mut self, name: &str, value: f32, range: RangeInclusive<f32>) -> f32 {
        // `contains` is false for NaN.
        if range.contains(&value) {
            return value;
        }
        let (least, most) = range.into_inner();
        self.refuse(format!("`{name}` is {value}, expected {least} to {most}"));
        least
    }

    pub fn span(&mut self, name: &str, span: Between, range: RangeInclusive<f32>) -> Between {
        let least = self.within(name, span.least, range.clone());
        let most = self.within(name, span.most, range);
        if least > most {
            self.refuse(format!(
                "`{name}` is ({least}, {most}), expected the least first"
            ));
        }
        Between::new(least, most)
    }

    pub fn vector(&mut self, name: &str, (x, y, z): (f32, f32, f32), most: f32) -> [f32; 3] {
        [x, y, z].map(|part| self.within(name, part, -most..=most))
    }

    pub fn color(&mut self, name: &str, text: &str) -> [u8; 3] {
        parse_hex_color(text).unwrap_or_else(|| {
            self.refuse(format!(
                "`{name}` is `{text}`, expected a colour `#rrggbb` (lowercase)"
            ));
            [0; 3]
        })
    }

    pub fn count(&mut self, name: &str, count: usize, range: RangeInclusive<usize>) {
        if !range.contains(&count) {
            let (least, most) = range.into_inner();
            self.refuse(format!(
                "`{name}`: {count} entries, expected {least} to {most}"
            ));
        }
    }

    pub fn name(&mut self, field: &str, name: &str) -> Option<String> {
        whole_name(name, self.pack, self.needs)
            .map_err(|message| self.refuse(format!("`{field}`: {message}")))
            .ok()
    }

    /// Names of blocks, biomes or weathers: whatever packs have them.
    pub fn names(&mut self, field: &str, names: Vec<String>) -> Vec<String> {
        self.count(field, names.len(), 0..=64);
        for name in names.iter().filter(|name| !is_valid_name(name)) {
            self.refuse(format!("`{field}`: `{name}`, expected `pack:name`"));
        }
        names
    }

    /// As [`Self::names`], one of them being also `#` and a tag.
    pub fn names_or_tags(&mut self, field: &str, names: &[String]) {
        self.count(field, names.len(), 0..=64);
        for name in names {
            if !is_valid_name(name.strip_prefix('#').unwrap_or(name)) {
                self.refuse(format!(
                    "`{field}`: `{name}`, expected `pack:name` or `#pack:tag`"
                ));
            }
        }
    }

    /// What a `replaces` names: something of another pack.
    pub fn replaces(&mut self, other: &str) -> Option<String> {
        let whole = self.name("replaces", other)?;
        if whole.split(':').next() == Some(self.pack) {
            self.refuse(format!("`replaces: \"{other}\"`: one of this pack itself"));
        }
        Some(whole)
    }
}

/// Which one is there in place of each one replaced, the last of those that replace each other. `all`: the
/// name of each, its file, and what it replaces.
pub(crate) fn replaced<'a>(
    all: impl Iterator<Item = (&'a str, &'a str, Option<&'a str>)>,
    problem: fn(&str, String) -> ContentError,
    errors: &mut Vec<ContentError>,
) -> BTreeMap<String, String> {
    // Each one replaced: by which, and its file.
    let mut by: BTreeMap<&str, (&str, &str)> = BTreeMap::new();
    for (name, file, replaces) in all {
        let Some(replaced) = replaces else {
            continue;
        };
        if let Some((_, other)) = by.insert(replaced, (name, file)) {
            let message = format!("{other} replaces it too: only one may");
            errors.push(problem(&format!("{file}: replaces `{replaced}`"), message));
        }
    }
    // A pack only replaces something of one it depends on, so that the way always ends.
    let last = |name: &str| {
        let mut shown = name;
        for _ in 0..by.len() {
            let Some((next, _)) = by.get(shown) else {
                break;
            };
            shown = next;
        }
        shown.to_owned()
    };
    (by.keys())
        .map(|name| ((*name).to_owned(), last(name)))
        .collect()
}
