//! Files of packs that other packs change, a field at a time (`item_changes/`, `rules/status_changes/`,
//! `rules/mode_changes/`): which files of changes may hold together, and what the files they change come to, as text for
//! the reader of those files. That reader judges the result as any other file, so that whatever a file may say may be
//! changed, a field written tomorrow too.
//!
//! What a change says is laid over the file it changes, field by field. That hangs on the packs and their files alone,
//! never on the order they are loaded in.

use std::collections::{BTreeMap, BTreeSet};

use ron::value::RawValue;
use serde::de::DeserializeOwned;

use crate::changes::{Clash, FileParts, Needs, Parts, clashes, pack_of, place};
use crate::checks::named_files;
use crate::pack::{ENGINE_PACK_ID, PackManifest, pack_set};
use crate::{ContentError, ParseError, parse_ron_with};

mod node;
#[cfg(test)]
mod tests;

use node::{Node, OWN_FILE, Woven};

/// The most files of changes of one kind a set of packs may have, all together.
pub const MAX_CHANGE_FILES: usize = 256;
/// The most things one of them may name.
pub const MAX_CHANGED: usize = 64;

/// Whom a file of changes names, and what it changes of them, which is not read yet.
pub(crate) type Said<'t> = (Vec<String>, &'t RawValue);

/// A kind of file that packs change.
pub(crate) struct Changeable {
    /// What one is, in messages: `item`.
    pub what: &'static str,
    /// The folder of the files that change them, from the pack's own.
    pub folder: &'static str,
    /// The field that names whom such a file changes: `items`.
    pub whom: &'static str,
    /// Reads such a file.
    pub read: for<'t> fn(&'t str) -> Result<Said<'t>, ParseError>,
    /// The most bytes one may have.
    pub most_bytes: usize,
    /// The lists whose entries each have a name, by where they are (`field.list`), with the field that says it. A change
    /// then says the entry of a name, which it changes or adds; an entry of any other list is only added, or taken away.
    /// No two entries of such a list may have one name.
    pub named: &'static [(&'static str, &'static str)],
    /// What may be written as one value instead of `(field: value)`, by where it is, with that field.
    pub short: &'static [(&'static str, &'static str)],
    /// What no pack changes, by where it is, and why.
    pub kept: &'static [(&'static str, &'static str)],
    /// The error of what is wrong with one, at a place, with a message.
    pub problem: fn(&str, String) -> ContentError,
}

impl Changeable {
    fn named_by(&self, path: &str) -> Option<&'static str> {
        let (_, by) = self.named.iter().find(|(list, _)| *list == path)?;
        Some(by)
    }

    fn short_of(&self, path: &str) -> Option<&'static str> {
        let (_, field) = self.short.iter().find(|(at, _)| *at == path)?;
        Some(field)
    }
}

/// One pack's files of changes of a kind, as the caller read them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ChangeSource<'a, S> {
    /// The pack's folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `(file name, contents)`.
    pub files: &'a [(S, S)],
}

/// A file that may be changed, as its own pack has it.
#[derive(Clone, Debug)]
pub(crate) struct Own<'a> {
    /// As messages show it.
    pub file: String,
    pub pack: &'a PackManifest,
    pub text: &'a str,
}

/// What a file comes to once changed.
#[derive(Clone, Debug)]
pub(crate) struct Changed<'a> {
    /// Its own file and those that changed it, as messages show them.
    pub at: String,
    /// Those that changed it, in order.
    pub by: Vec<String>,
    /// The ids of the packs that have them.
    pub by_packs: BTreeSet<String>,
    /// Its pack, which may name what the packs that changed it may: whether each of these may name what its own file does
    /// is asked already.
    pub pack: PackManifest,
    woven: Woven<'a>,
    /// Its own file, then each that changed it, by its number in `woven`, with their texts.
    files: Vec<(String, &'a str)>,
}

impl Changed<'_> {
    /// Its text, for a reader that takes one.
    pub fn text(&self) -> &str {
        &self.woven.text
    }

    /// Reads it. What is wrong is told where it is written, be it in its own file or in one that changed it.
    pub fn parse<T: DeserializeOwned>(&self, options: &ron::Options) -> Result<T, ContentError> {
        parse_ron_with(options, self.text()).map_err(|error| self.told(error))
    }

    fn told(&self, error: ParseError) -> ContentError {
        let message = format!("{} (in {})", error.message, self.at);
        let at = offset(self.text(), error.line, error.col);
        let found = self.woven.written_at(at).and_then(|(piece, within)| {
            let (file, text) = self.files.get(piece.file)?;
            // The piece is a part of that text: where it begins in it is how far apart they are.
            let from = piece
                .text
                .as_ptr()
                .addr()
                .checked_sub(text.as_ptr().addr())?;
            let (line, col) = line_and_column(text.get(..from + within)?);
            Some((file, line, col))
        });
        match found {
            Some((file, line, col)) => ContentError::Parse {
                file: file.clone(),
                error: ParseError { line, col, message },
            },
            None => ContentError::Parse {
                file: self.at.clone(),
                error: ParseError { message, ..error },
            },
        }
    }
}

/// The byte of `text` at this line and column, each counted from 1.
fn offset(text: &str, line: usize, col: usize) -> usize {
    let lines = text.split_inclusive('\n').take(line.saturating_sub(1));
    let before: usize = lines.map(str::len).sum();
    let rest = text.get(before..).unwrap_or_default();
    let within: usize = (rest.chars().take(col.saturating_sub(1)))
        .map(char::len_utf8)
        .sum();
    before + within
}

/// The line and the column that come after `before`, each counted from 1.
fn line_and_column(before: &str) -> (usize, usize) {
    let line = before.matches('\n').count() + 1;
    let last = before.rsplit('\n').next().unwrap_or_default();
    (line, last.chars().count() + 1)
}

/// A file of changes.
struct Change<'a> {
    file: String,
    pack: &'a PackManifest,
    text: &'a str,
    /// What it takes away, before anything else.
    without: Vec<String>,
    says: Node<'a>,
}

impl Change<'_> {
    /// Each thing it says, and how.
    fn parts(&self, kind: &Changeable) -> Parts {
        let gone = self.without.iter().map(|part| (part.clone(), None));
        let mut parts: Parts = gone.collect();
        // What it takes away and says anew is what it says.
        self.says.parts("", kind, &mut parts);
        parts
    }
}

/// Those of the files `own`, by the name of what each is, that `packs` change, as they come to be. Any mistake in a file
/// of changes goes in `errors`, and nothing is changed then: what builds on it would be told for nothing.
pub(crate) fn changed<'a, S: AsRef<str>>(
    kind: &Changeable,
    packs: &[ChangeSource<'a, S>],
    own: &BTreeMap<String, Own<'a>>,
    errors: &mut Vec<ContentError>,
) -> BTreeMap<String, Changed<'a>> {
    let count: usize = packs.iter().map(|pack| pack.files.len()).sum();
    if count == 0 {
        return BTreeMap::new();
    }
    if count > MAX_CHANGE_FILES {
        let message = format!("{count} files, at most {MAX_CHANGE_FILES}");
        errors.push((kind.problem)(kind.folder, message));
        return BTreeMap::new();
    }
    let before = errors.len();
    let manifests: Vec<PackManifest> = packs.iter().map(|pack| pack.manifest.clone()).collect();
    let needs: Needs<'a> = (packs.iter())
        .map(|pack| pack.manifest.id.as_str())
        .map(|id| (id, pack_set(&manifests, [id])))
        .collect();
    let mut files: Vec<(&'a PackManifest, String, &'a str)> = Vec::with_capacity(count);
    for pack in packs {
        let folder = format!("{}/{}", pack.dir, kind.folder);
        let there = named_files(&folder, pack.files, errors);
        files.extend((there.into_iter()).map(|(_, file, text)| (pack.manifest, file, text)));
    }
    files.sort_by_cached_key(|(pack, file, _)| (place(&pack.id, &needs), file.clone()));

    let mut all: Vec<Change<'a>> = Vec::with_capacity(files.len());
    // Those of each thing, by their places in `all`, in order.
    let mut of: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (pack, file, text) in files {
        // Its own file is `OWN_FILE`.
        match read(kind, pack, (&file, text), all.len() + 1) {
            Ok((whom, change)) => {
                let (whom, mut wrong) = names(kind, pack, whom, own);
                for name in whom {
                    of.entry(name).or_default().push(all.len());
                }
                wrong.extend(wrong_by_itself(kind, &change));
                errors.extend((wrong.into_iter()).map(|message| (kind.problem)(&file, message)));
                all.push(change);
            }
            Err(error) => errors.push(error),
        }
    }
    let said: Vec<FileParts<'_>> = (all.iter())
        .map(|one| FileParts {
            file: &one.file,
            pack: &one.pack.id,
            parts: one.parts(kind),
        })
        .collect();
    for Clash { at, message, .. } in clashes(&said, &of, &needs) {
        errors.push((kind.problem)(&at, message));
    }
    if errors.len() > before {
        return BTreeMap::new();
    }

    let mut made = BTreeMap::new();
    // What each takes away that one of those it changes had.
    let mut there: BTreeSet<(usize, &str)> = BTreeSet::new();
    for (name, places) in &of {
        let Some(own) = own.get(name) else {
            continue;
        };
        let Ok(mut node) = Node::of_file(own.text, OWN_FILE, kind) else {
            // Whoever reads it says why; what is taken from it may have been there.
            for &at in places {
                let gone = all.get(at).into_iter().flat_map(|one| &one.without);
                there.extend(gone.map(|part| (at, part.as_str())));
            }
            continue;
        };
        // What another took away first is no mistake of a later one.
        let mut gone: BTreeSet<&str> = BTreeSet::new();
        for (at, one) in places.iter().filter_map(|&at| Some((at, all.get(at)?))) {
            for part in &one.without {
                if node.take_away(part, "", kind) || gone.contains(part.as_str()) {
                    there.insert((at, part.as_str()));
                    gone.insert(part.as_str());
                }
            }
            node.lay(&one.says, "", kind);
        }
        made.insert(name.clone(), woven(own, &node, places, &all));
    }
    for (at, one) in all.iter().enumerate() {
        for part in &one.without {
            if !there.contains(&(at, part.as_str())) {
                let message = format!(
                    "`changes.without`: no {} it changes has `{part}`",
                    kind.what
                );
                errors.push((kind.problem)(&one.file, message));
            }
        }
    }
    made
}

/// What the file `own`, changed by those of `all` at `places`, comes to.
fn woven<'a>(own: &Own<'a>, node: &Node<'a>, places: &[usize], all: &[Change<'a>]) -> Changed<'a> {
    let changes: Vec<&Change<'a>> = places.iter().filter_map(|&at| all.get(at)).collect();
    let by: Vec<String> = changes.iter().map(|one| one.file.clone()).collect();
    let mut pack = own.pack.clone();
    for one in &changes {
        pack.depends.extend(one.pack.depends.iter().cloned());
        pack.depends.push(crate::pack::Dependency {
            id: one.pack.id.clone(),
            version: semver::VersionReq::STAR,
        });
    }
    let mut woven = Woven::default();
    node.write(&mut woven);
    let files = std::iter::once((own.file.clone(), own.text))
        .chain(all.iter().map(|one| (one.file.clone(), one.text)));
    Changed {
        at: format!("{}, changed by {}", own.file, by.join(", ")),
        by,
        by_packs: (changes.iter()).map(|one| one.pack.id.clone()).collect(),
        pack,
        woven,
        files: files.collect(),
    }
}

/// The file of changes `file` of `pack`, of this number: whom it names, and what it says.
fn read<'a>(
    kind: &Changeable,
    pack: &'a PackManifest,
    (file, text): (&str, &'a str),
    number: usize,
) -> Result<(Vec<String>, Change<'a>), ContentError> {
    if text.len() > kind.most_bytes {
        let message = format!("{} bytes, at most {}", text.len(), kind.most_bytes);
        return Err((kind.problem)(file, message));
    }
    let (whom, changes) = (kind.read)(text).map_err(|error| ContentError::Parse {
        file: file.to_owned(),
        error,
    })?;
    let mut says = Node::of_value(changes, number, kind);
    if !says.has_fields() {
        let message = format!(
            "`changes`: expected `(field: value, ..)`, as in the file of one {}",
            kind.what
        );
        return Err((kind.problem)(file, message));
    }
    let Some(without) = says.take_texts("without") else {
        let message = "`changes.without`: expected a list of texts, `[\"field\", ..]`".to_owned();
        return Err((kind.problem)(file, message));
    };
    let change = Change {
        file: file.to_owned(),
        pack,
        text,
        without,
        says,
    };
    Ok((whom, change))
}

/// The things that `whom` names, each of `own` and of a pack that `pack` depends on, and what is wrong with the others.
fn names(
    kind: &Changeable,
    pack: &PackManifest,
    whom: Vec<String>,
    own: &BTreeMap<String, Own<'_>>,
) -> (BTreeSet<String>, Vec<String>) {
    let (what, field) = (kind.what, kind.whom);
    let mut wrong = Vec::new();
    if !(1..=MAX_CHANGED).contains(&whom.len()) {
        let count = whom.len();
        wrong.push(format!(
            "`{field}`: {count} entries, expected 1 to {MAX_CHANGED}"
        ));
    }
    let mut found = BTreeSet::new();
    for name in whom.into_iter().take(MAX_CHANGED) {
        let message = if !game_voxel::registry::is_valid_name(&name) {
            format!("`{field}`: `{name}` is no name of one {what}, `pack:name`")
        } else if pack_of(&name) == pack.id {
            format!("`{field}`: `{name}` is of this pack itself, whose own file says it")
        } else if let Err(message) = may_name(pack, pack_of(&name)) {
            format!("`{field}`: `{name}`: {message}")
        } else if !own.contains_key(&name) {
            format!("`{field}`: no loaded pack has the {what} `{name}`")
        } else if found.contains(&name) {
            format!("`{field}`: `{name}` is there twice")
        } else {
            found.insert(name);
            continue;
        };
        wrong.push(message);
    }
    (found, wrong)
}

/// Whether `pack` may name things of the pack `other`.
fn may_name(pack: &PackManifest, other: &str) -> Result<(), String> {
    let mut depends = pack.depends.iter();
    if other == pack.id || other == ENGINE_PACK_ID || depends.any(|dep| dep.id == other) {
        Ok(())
    } else {
        let id = &pack.id;
        Err(format!("pack `{id}` does not depend on `{other}`"))
    }
}

/// What a file says that cannot be, whatever it changes.
fn wrong_by_itself(kind: &Changeable, change: &Change<'_>) -> Vec<String> {
    let mut wrong = Vec::new();
    if change.says.is_empty() && change.without.is_empty() {
        wrong.push("`changes`: it says nothing".to_owned());
    }
    for (list, by) in change.says.nameless("", kind) {
        wrong.push(format!(
            "`changes.{list}`: each entry says its `{by}`, of one that is there or of a new one"
        ));
    }
    let parts = change.parts(kind);
    for (kept, why) in kind.kept {
        if parts.keys().any(|part| crate::changes::holds(kept, part)) {
            wrong.push(format!("`changes`: `{kept}` is no change's to say: {why}"));
        }
    }
    let mut gone = BTreeSet::new();
    for part in &change.without {
        if !gone.insert(part) {
            wrong.push(format!("`changes.without`: `{part}` is there twice"));
        }
    }
    let mut named = BTreeSet::new();
    change.says.names(&mut named);
    for name in named {
        if let Err(message) = may_name(change.pack, pack_of(name)) {
            wrong.push(format!("`{name}`: {message}"));
        }
    }
    wrong
}
