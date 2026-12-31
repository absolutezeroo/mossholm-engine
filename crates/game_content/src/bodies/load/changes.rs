//! What packs change of the bodies of others (`body_changes/<name>.ron`, ADR 0055): whom each file changes, and which two
//! may not both.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use super::{BodyFile, BodySource, Says, parsed, problem};
use crate::checks::Checks;
use crate::pack::{PackManifest, pack_set};
use crate::{ContentError, file_stem};

/// The most files of changes of a set of packs.
const MAX_BODY_CHANGES: usize = 256;
/// The most bodies one file changes.
const MAX_BODY_CHANGE_NAMES: usize = 64;

/// Contents of a `body_changes/<name>.ron` file: what this pack changes of the bodies of the packs it depends on.
///
/// ```ron
/// // content/mymod/body_changes/light.ron
/// (
///     bodies: ["other:walker"],
///     changes: (
///         walk: (speed: 5.0),
///         jump: (height: 2.0),
///     ),
/// )
/// ```
///
/// What a change says holds for the bodies that are `based_on` the changed one too, unless their own files, or a change
/// that names them, say otherwise. Two files may change one body, as long as they do not say one field of it otherwise: that is refused, unless
/// the pack of one depends on the pack of the other, and then has the last word.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BodyChangeFile {
    /// Whom it changes, 1 to 64 names: a body of a pack that this one depends on, `pack:name`, the one that its game
    /// gives players too. One of this pack says it in its own file.
    bodies: Vec<String>,
    /// What changes, in the words of a body's own file: each field said here, inside `walk`, a posture and the others
    /// too, takes the place of that body's, and what is left out stays as it is. No `based_on`.
    changes: BodyFile,
}

/// The packs that each needs, itself among them, by its id.
type Needs<'a> = BTreeMap<&'a str, BTreeSet<String>>;

/// The changes of every pack, one that depends on another after it, whatever order the packs are given in.
#[derive(Default)]
pub(super) struct Changes<'a> {
    all: Vec<Change<'a>>,
    /// Those of each body that a file names, by their places in `all`, in order.
    of: BTreeMap<String, Vec<usize>>,
}

/// What one file changes.
struct Change<'a> {
    file: String,
    pack: &'a str,
    says: Says,
}

/// What the packs change of the bodies `known`, those that have a file.
pub(super) fn all_changes<'a, S: AsRef<str>>(
    packs: &[BodySource<'a, S>],
    known: &BTreeSet<&str>,
    errors: &mut Vec<ContentError>,
) -> Changes<'a> {
    let mut changes = Changes::default();
    let files: usize = packs.iter().map(|pack| pack.changes.len()).sum();
    if files == 0 {
        return changes;
    }
    if files > MAX_BODY_CHANGES {
        let message = format!("{files} files, at most {MAX_BODY_CHANGES}");
        errors.push(problem("body_changes", message));
        return changes;
    }
    let manifests: Vec<PackManifest> = packs.iter().map(|pack| pack.manifest.clone()).collect();
    let mut ordered: Vec<(&BodySource<'a, S>, BTreeSet<String>)> = packs
        .iter()
        .map(|pack| (pack, pack_set(&manifests, [pack.manifest.id.as_str()])))
        .collect();
    // A pack needs all that those it depends on need, and itself: it needs more than each.
    ordered.sort_by(|(a, a_needs), (b, b_needs)| {
        (a_needs.len(), &a.manifest.id).cmp(&(b_needs.len(), &b.manifest.id))
    });
    for (pack, needs) in &ordered {
        for (name, text) in pack.changes {
            changes.read(
                (*pack, needs),
                (name.as_ref(), text.as_ref()),
                known,
                errors,
            );
        }
    }
    let needs: Needs<'_> = (ordered.into_iter())
        .map(|(pack, needs)| (pack.manifest.id.as_str(), needs))
        .collect();
    changes.refuse_clashes(&needs, errors);
    changes
}

impl<'a> Changes<'a> {
    /// Adds what the file `name` of `pack` says.
    fn read<S>(
        &mut self,
        (pack, needs): (&BodySource<'a, S>, &BTreeSet<String>),
        (name, text): (&str, &str),
        known: &BTreeSet<&str>,
        errors: &mut Vec<ContentError>,
    ) {
        let file = format!("{}/body_changes/{name}", pack.dir);
        if file_stem(name, "ron").is_none() {
            errors.push(ContentError::InvalidFileName {
                file,
                extension: "ron",
            });
            return;
        }
        let BodyChangeFile { bodies, changes } = match parsed(&file, text) {
            Ok(says) => says,
            Err(error) => {
                errors.push(error);
                return;
            }
        };
        let id = pack.manifest.id.as_str();
        let mut checks = Checks {
            at: file.clone(),
            pack: id,
            needs,
            errors,
            problem,
        };
        let (based_on, says) = changes.parts();
        if based_on.is_some() {
            checks.refuse(
                "`changes.based_on`: what a body is based on is its own file's to say".to_owned(),
            );
        } else if says.said().is_empty() {
            checks.refuse("`changes`: it says nothing".to_owned());
        }
        for error in says.out_of_range() {
            checks.refuse(format!("`changes`: {error}"));
        }
        for body in whom(&mut checks, &bodies, known) {
            self.of.entry(body).or_default().push(self.all.len());
        }
        self.all.push(Change {
            file,
            pack: id,
            says,
        });
    }

    /// Those of the body `name`, each with its file, the one that has the last word first.
    pub(super) fn of(&self, name: &str) -> impl Iterator<Item = (&str, &Says)> {
        let places = self.of.get(name).into_iter().flatten().rev();
        places.filter_map(move |&at| {
            let change = self.all.get(at)?;
            Some((change.file.as_str(), &change.says))
        })
    }

    /// Two files that say one field of one body otherwise, neither of a pack that depends on the other's: which holds
    /// would be a matter of order, and nobody would be told.
    fn refuse_clashes(&self, needs: &Needs<'_>, errors: &mut Vec<ContentError>) {
        // Each field that a file says, as its author writes it: as many digits as it takes to be that value again, so that
        // two that are written alike are the same.
        let said: Vec<BTreeMap<String, String>> = (self.all.iter())
            .map(|one| one.says.said().into_iter().collect())
            .collect();
        // What two files say otherwise does not hang on the body: once for each two is enough.
        let mut held = BTreeSet::new();
        for (body, places) in &self.of {
            for (nth, &later) in places.iter().enumerate() {
                for &first in places.iter().take(nth) {
                    if !held.insert((first, later)) {
                        continue;
                    }
                    let (Some(one), Some(other)) = (self.all.get(later), self.all.get(first))
                    else {
                        continue;
                    };
                    let depends = one.pack != other.pack
                        && (needs.get(one.pack)).is_some_and(|needs| needs.contains(other.pack));
                    if depends {
                        continue;
                    }
                    let (Some(its), Some(others)) = (said.get(later), said.get(first)) else {
                        continue;
                    };
                    let clashing = (its.iter()).filter(|(field, value)| {
                        (others.get(field.as_str())).is_some_and(|other| other != *value)
                    });
                    let clashing: Vec<&str> = clashing.map(|(field, _)| field.as_str()).collect();
                    if clashing.is_empty() {
                        continue;
                    }
                    // One message for the two files, however much they disagree on.
                    let message = format!(
                        "`{}` of `{body}` is changed by {} too, otherwise: one must leave it, or its pack depend on the other's",
                        clashing.join("`, `"),
                        other.file
                    );
                    errors.push(problem(&one.file, message));
                }
            }
        }
    }
}

/// The bodies that `names` are, each of a pack that this one depends on.
fn whom(checks: &mut Checks<'_>, names: &[String], known: &BTreeSet<&str>) -> BTreeSet<String> {
    checks.count("bodies", names.len(), 1..=MAX_BODY_CHANGE_NAMES);
    let mut whom = BTreeSet::new();
    for name in names {
        let Some(whole) = checks.name("bodies", name) else {
            continue;
        };
        if whole.split(':').next() == Some(checks.pack) {
            checks.refuse(format!(
                "`bodies`: `{whole}` is of this pack itself, whose own file says it"
            ));
        } else if known.contains(whole.as_str()) {
            whom.insert(whole);
        } else {
            checks.refuse(format!("`bodies`: no pack has the body `{whole}`"));
        }
    }
    whom
}
