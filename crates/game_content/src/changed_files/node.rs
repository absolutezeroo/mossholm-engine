//! A file of a pack cut into what it says, field by field, each piece as its author wrote it: what one file says can then
//! be laid over what another does without knowing what any of it means, and a mistake told where it was written.

use std::collections::BTreeSet;
use std::fmt;

use ron::value::RawValue;
use serde::de::{self, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

use super::Changeable;
use crate::changes::Parts;
use crate::{ParseError, parse_ron_borrowed};

/// Some text of a file, and the number of that file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Piece<'t> {
    pub text: &'t str,
    pub file: usize,
}

/// The number of the file that is changed.
pub(super) const OWN_FILE: usize = 0;

/// A value of a file.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Node<'t> {
    /// The whole of it, where it was first written.
    from: Piece<'t>,
    holds: Holds<'t>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
enum Holds<'t> {
    /// `(name: .., ..)`.
    Fields(Vec<(Piece<'t>, Node<'t>)>),
    /// `{"name": .., ..}`, each name as it is written.
    Map(Vec<(Piece<'t>, Node<'t>)>),
    /// `[.., ..]`.
    List(Vec<Node<'t>>),
    /// Anything else, which is not looked into.
    Value,
}

/// A file made of pieces of several: its text, and where each piece of it was written.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) struct Woven<'t> {
    pub text: String,
    /// Where each begins in `text`, in order.
    pub pieces: Vec<(usize, Piece<'t>)>,
}

impl<'t> Node<'t> {
    /// What the whole file `text`, of the number `file`, says; `kind` is what it is about.
    pub fn of_file(text: &'t str, file: usize, kind: &Changeable) -> Result<Self, ParseError> {
        let fields: Fields<'t> = parse_ron_borrowed(text)?;
        let from = Piece { text, file };
        Ok(fields.node(from).settled("", kind))
    }

    /// What `raw`, in a file of the number `file`, says.
    pub fn of_value(raw: &'t RawValue, file: usize, kind: &Changeable) -> Self {
        Self::read(raw, file).settled("", kind)
    }

    fn read(raw: &'t RawValue, file: usize) -> Self {
        let text = raw.trim().get_ron();
        let from = Piece { text, file };
        // A value that is more than it looks like, such as a tuple, is not looked into.
        let holds = match text.as_bytes().first() {
            Some(b'(') => {
                let fields = parse_ron_borrowed::<Fields<'t>>(text);
                return fields.map_or_else(|_| Self::value(from), |fields| fields.node(from));
            }
            Some(b'{') => {
                parse_ron_borrowed::<RawEntries<'t>>(text)
                    .ok()
                    .map(|RawEntries(entries)| {
                        let entry = |(name, value): (&'t RawValue, &'t RawValue)| {
                            let text = name.trim().get_ron();
                            (Piece { text, file }, Self::read(value, file))
                        };
                        Holds::Map(entries.into_iter().map(entry).collect())
                    })
            }
            Some(b'[') => parse_ron_borrowed::<Vec<&'t RawValue>>(text)
                .ok()
                .map(|all| Holds::List(all.into_iter().map(|one| Self::read(one, file)).collect())),
            // A field that may be left out may be written so.
            Some(b'S') => {
                if let Ok(Some(inner)) = parse_ron_borrowed::<Option<&'t RawValue>>(text) {
                    return Self::read(inner, file);
                }
                None
            }
            _ => None,
        };
        Self {
            from,
            holds: holds.unwrap_or(Holds::Value),
        }
    }

    const fn value(from: Piece<'t>) -> Self {
        Self {
            from,
            holds: Holds::Value,
        }
    }

    /// The same, each thing that `kind` lets write shortly written in full: two files then say one thing in one way.
    fn settled(self, path: &str, kind: &Changeable) -> Self {
        let Self { from, holds } = self;
        let holds = match holds {
            Holds::Value => match kind.short_of(path) {
                Some(field) => Holds::Fields(vec![(
                    Piece {
                        text: field,
                        file: from.file,
                    },
                    Self::value(from),
                )]),
                None => Holds::Value,
            },
            Holds::Fields(fields) => {
                let each = fields.into_iter().map(|(name, one)| {
                    let at = join(path, name.text);
                    (name, one.settled(&at, kind))
                });
                let fields = Holds::Fields(each.collect());
                if kind.named_by(path).is_some() {
                    // The only entry of a list, written alone.
                    let alone = Self {
                        from,
                        holds: fields,
                    };
                    Holds::List(vec![alone])
                } else {
                    fields
                }
            }
            Holds::Map(entries) => {
                let each = entries.into_iter().map(|(name, one)| {
                    let at = join(path, unquoted(name.text));
                    (name, one.settled(&at, kind))
                });
                Holds::Map(each.collect())
            }
            Holds::List(all) => {
                let each = all.into_iter().map(|one| match one.holds {
                    // Its fields are those of the list: `settled` would take it for a list again.
                    Holds::Fields(fields) => {
                        let fields = fields.into_iter().map(|(name, one)| {
                            let at = join(path, name.text);
                            (name, one.settled(&at, kind))
                        });
                        Self {
                            from: one.from,
                            holds: Holds::Fields(fields.collect()),
                        }
                    }
                    _ => one,
                });
                Holds::List(each.collect())
            }
        };
        Self { from, holds }
    }

    /// Takes the field `name` out of it, the list of texts that it is; `None`: it is something else. None at all is an
    /// empty list.
    pub fn take_texts(&mut self, name: &str) -> Option<Vec<String>> {
        let Holds::Fields(fields) = &mut self.holds else {
            return None;
        };
        let Some(at) = fields.iter().position(|(field, _)| field.text == name) else {
            return Some(Vec::new());
        };
        let Holds::List(all) = fields.remove(at).1.holds else {
            return None;
        };
        (all.into_iter())
            .map(|one| quoted(one.from.text).map(str::to_owned))
            .collect()
    }

    /// Whether it has fields, be it none.
    pub const fn has_fields(&self) -> bool {
        matches!(self.holds, Holds::Fields(_))
    }

    /// Whether it says nothing at all.
    pub fn is_empty(&self) -> bool {
        match &self.holds {
            Holds::Fields(all) | Holds::Map(all) => all.is_empty(),
            Holds::List(all) => all.is_empty(),
            Holds::Value => false,
        }
    }

    /// Lays what `over` says over it, `path` being where both are: a field takes the place of the same field, a name that of
    /// the same name; an entry is added to a list, or changes the one of its name where the entries have one.
    pub fn lay(&mut self, over: &Self, path: &str, kind: &Changeable) {
        match (&mut self.holds, &over.holds) {
            (Holds::Fields(old), Holds::Fields(new)) => {
                for (name, value) in new {
                    match old.iter_mut().find(|(there, _)| there.text == name.text) {
                        Some((_, there)) => there.lay(value, &join(path, name.text), kind),
                        None => old.push((*name, value.clone())),
                    }
                }
            }
            (Holds::Map(old), Holds::Map(new)) => {
                for (name, value) in new {
                    let bare = unquoted(name.text);
                    match (old.iter_mut()).find(|(there, _)| unquoted(there.text) == bare) {
                        Some((_, there)) => there.lay(value, &join(path, bare), kind),
                        None => old.push((*name, value.clone())),
                    }
                }
            }
            (Holds::List(old), Holds::List(new)) => {
                let by = kind.named_by(path);
                for (at, value) in new.iter().enumerate() {
                    let same = by.and_then(|by| {
                        let name = value.name(by)?;
                        old.iter().position(|there| there.name(by) == Some(name))
                    });
                    if let Some(there) = same.and_then(|at| old.get_mut(at)) {
                        there.lay(value, path, kind);
                        continue;
                    }
                    let text = value.text();
                    let is_there = if matches!(value.holds, Holds::Value) {
                        // A text is there once.
                        old.iter().any(|there| there.text() == text)
                    } else {
                        // What two files of changes add alike is there as often as the one that says it the most
                        // does, over what the thing has itself.
                        let others = (old.iter()).filter(|there| {
                            let file = there.from.file;
                            file != OWN_FILE && file != value.from.file && there.text() == text
                        });
                        let said = (new.iter().take(at)).filter(|one| one.text() == text);
                        said.count() < others.count()
                    };
                    if !is_there {
                        old.push(value.clone());
                    }
                }
            }
            (old, new) => {
                old.clone_from(new);
                self.from = over.from;
            }
        }
    }

    /// Takes away what `part` names, `path` being where this is; whether it was there.
    pub fn take_away(&mut self, part: &str, path: &str, kind: &Changeable) -> bool {
        let (first, rest) = match part.split_once('.') {
            Some((first, rest)) => (first, Some(rest)),
            None => (part, None),
        };
        match &mut self.holds {
            Holds::Fields(all) | Holds::Map(all) => {
                let Some(at) = (all.iter()).position(|(name, _)| unquoted(name.text) == first)
                else {
                    return false;
                };
                let Some(rest) = rest else {
                    all.remove(at);
                    return true;
                };
                (all.get_mut(at))
                    .is_some_and(|(_, one)| one.take_away(rest, &join(path, first), kind))
            }
            Holds::List(all) => {
                let by = kind.named_by(path);
                let is = |one: &Self| match by {
                    Some(by) => one.name(by) == Some(first),
                    None => unquoted(one.from.text) == first,
                };
                let Some(rest) = rest else {
                    let count = all.len();
                    all.retain(|one| !is(one));
                    return all.len() < count;
                };
                (all.iter_mut())
                    .find(|one| is(one))
                    .is_some_and(|one| one.take_away(rest, path, kind))
            }
            Holds::Value => false,
        }
    }

    /// The lists, by where they are, with an entry that does not say its name where it must.
    pub fn nameless<'k>(&self, path: &str, kind: &'k Changeable) -> BTreeSet<(String, &'k str)> {
        let mut found = BTreeSet::new();
        match &self.holds {
            Holds::Fields(all) | Holds::Map(all) => {
                for (name, one) in all {
                    found.extend(one.nameless(&join(path, unquoted(name.text)), kind));
                }
            }
            Holds::List(all) => {
                if let Some(by) = kind.named_by(path)
                    && all.iter().any(|one| one.name(by).is_none())
                {
                    found.insert((path.to_owned(), by));
                }
            }
            Holds::Value => {}
        }
        found
    }

    /// Each thing it says, and how, for whoever holds two files against each other.
    pub fn parts(&self, path: &str, kind: &Changeable, parts: &mut Parts) {
        if self.is_empty() && !path.is_empty() {
            parts.insert(path.to_owned(), Some("nothing".to_owned()));
            return;
        }
        match &self.holds {
            Holds::Fields(all) | Holds::Map(all) => {
                for (name, one) in all {
                    one.parts(&join(path, unquoted(name.text)), kind, parts);
                }
            }
            Holds::List(all) => {
                let by = kind.named_by(path);
                for one in all {
                    let Some((by, name)) = by.and_then(|by| Some((by, one.name(by)?))) else {
                        let text = one.text();
                        parts.insert(join(path, unquoted(&text)), Some("there".to_owned()));
                        continue;
                    };
                    let at = join(path, name);
                    let Holds::Fields(fields) = &one.holds else {
                        continue;
                    };
                    let said = fields.iter().filter(|(field, _)| field.text != by);
                    let before = parts.len();
                    for (field, one) in said {
                        one.parts(&join(&at, field.text), kind, parts);
                    }
                    if parts.len() == before {
                        parts.insert(at, Some("there".to_owned()));
                    }
                }
            }
            Holds::Value => {
                parts.insert(path.to_owned(), Some(self.text()));
            }
        }
    }

    /// Every name of a thing of a pack that it holds, `pack:name`, without the `#` of a tag nor a state.
    pub fn names(&self, found: &mut BTreeSet<&'t str>) {
        match &self.holds {
            Holds::Fields(all) => all.iter().for_each(|(_, one)| one.names(found)),
            Holds::Map(all) => {
                for (name, one) in all {
                    found.extend(names_in(name.text));
                    one.names(found);
                }
            }
            Holds::List(all) => all.iter().for_each(|one| one.names(found)),
            Holds::Value => found.extend(names_in(self.from.text)),
        }
    }

    /// Writes it at the end of `woven`.
    pub fn write(&self, woven: &mut Woven<'t>) {
        let named = |woven: &mut Woven<'t>, all: &[(Piece<'t>, Self)]| {
            for (name, one) in all {
                woven.push(*name);
                woven.text.push_str(": ");
                one.write(woven);
                woven.text.push_str(", ");
            }
        };
        match &self.holds {
            Holds::Fields(all) => {
                woven.text.push('(');
                named(woven, all);
                woven.text.push(')');
            }
            Holds::Map(all) => {
                woven.text.push('{');
                named(woven, all);
                woven.text.push('}');
            }
            Holds::List(all) => {
                woven.text.push('[');
                for one in all {
                    one.write(woven);
                    woven.text.push_str(", ");
                }
                woven.text.push(']');
            }
            Holds::Value => woven.push(self.from),
        }
    }

    /// The name of an entry of a list, in its field `by`.
    fn name(&self, by: &str) -> Option<&'t str> {
        let Holds::Fields(fields) = &self.holds else {
            return None;
        };
        let (_, name) = fields.iter().find(|(field, _)| field.text == by)?;
        quoted(name.from.text)
    }

    /// It as text, the same for two that are written alike but for spaces, a comma after the last entry, or the way a number
    /// is.
    fn text(&self) -> String {
        if let Ok(number) = self.from.text.parse::<f64>() {
            return number.to_string();
        }
        let mut inside = false;
        let mut text = String::with_capacity(self.from.text.len());
        for letter in self.from.text.chars() {
            inside ^= letter == '"';
            if !inside {
                if letter.is_whitespace() {
                    continue;
                }
                if matches!(letter, ')' | ']' | '}') && text.ends_with(',') {
                    text.pop();
                }
            }
            text.push(letter);
        }
        text
    }
}

impl<'t> Woven<'t> {
    fn push(&mut self, piece: Piece<'t>) {
        self.pieces.push((self.text.len(), piece));
        self.text.push_str(piece.text);
    }

    /// Where the byte `at` of its text was written: the piece it is in, or the last before it, and how far in that.
    pub fn written_at(&self, at: usize) -> Option<(Piece<'t>, usize)> {
        let (from, piece) = self.pieces.iter().rev().find(|(from, _)| *from <= at)?;
        Some((*piece, (at - from).min(piece.text.len())))
    }
}

/// The fields of a file or of a value, none of them read.
struct Fields<'t>(Vec<(&'t str, &'t RawValue)>);

impl<'t> Fields<'t> {
    fn node(self, from: Piece<'t>) -> Node<'t> {
        let file = from.file;
        let each = (self.0.into_iter())
            .map(|(name, value)| (Piece { text: name, file }, Node::read(value, file)));
        Node {
            from,
            holds: Holds::Fields(each.collect()),
        }
    }
}

impl<'de: 't, 't> Deserialize<'de> for Fields<'t> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Each;

        impl<'de> Visitor<'de> for Each {
            type Value = Fields<'de>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("`(field: value, ..)`")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Fields<'de>, A::Error> {
                let mut fields: Vec<(&'de str, &'de RawValue)> = Vec::new();
                while let Some(name) = map.next_key::<&'de str>()? {
                    if fields.iter().any(|(there, _)| *there == name) {
                        return Err(de::Error::custom(format!("`{name}` is there twice")));
                    }
                    fields.push((name, map.next_value()?));
                }
                Ok(Fields(fields))
            }

            fn visit_unit<E: de::Error>(self) -> Result<Fields<'de>, E> {
                Ok(Fields(Vec::new()))
            }

            // `( )`, with a space or a comment in it.
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Fields<'de>, A::Error> {
                match seq.next_element::<IgnoredAny>()? {
                    None => Ok(Fields(Vec::new())),
                    Some(_) => Err(de::Error::invalid_type(de::Unexpected::Seq, &self)),
                }
            }
        }

        deserializer.deserialize_any(Each)
    }
}

/// The entries of a map, none of them read.
struct RawEntries<'t>(Vec<(&'t RawValue, &'t RawValue)>);

impl<'de: 't, 't> Deserialize<'de> for RawEntries<'t> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Each;

        impl<'de> Visitor<'de> for Each {
            type Value = RawEntries<'de>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("`{name: value, ..}`")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<RawEntries<'de>, A::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    entries.push(entry);
                }
                Ok(RawEntries(entries))
            }
        }

        deserializer.deserialize_map(Each)
    }
}

/// `path.name`, or `name` at the top.
fn join(path: &str, name: &str) -> String {
    if path.is_empty() {
        name.to_owned()
    } else {
        format!("{path}.{name}")
    }
}

/// What is between the quotes of `text`, when it is written between two.
fn quoted(text: &str) -> Option<&str> {
    text.strip_prefix('"')?.strip_suffix('"')
}

/// `text` without its quotes, if it has any.
fn unquoted(text: &str) -> &str {
    quoted(text).unwrap_or(text)
}

/// The names `pack:name` among the quoted texts of `text`.
fn names_in(text: &str) -> impl Iterator<Item = &str> {
    (text.split('"').skip(1).step_by(2)).filter_map(|name| {
        let bare = name.strip_prefix('#').unwrap_or(name);
        let bare = bare.split_once('[').map_or(bare, |(bare, _)| bare);
        game_voxel::registry::is_valid_name(bare).then_some(bare)
    })
}
