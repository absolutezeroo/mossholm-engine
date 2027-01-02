//! What a pack says of its own checks, in the files of its folder `tests/lab/`: what is not to be checked and why, and
//! which of its scenarios (`cargo xtask mod-test`) is about what the lab cannot play, as a script's doing.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use super::ledger::Outcome;

/// The most bytes one file may have.
const MAX_BYTES: usize = 64 * 1024;

/// A `check` of an item is a section of its file, and a part of it after a dot. Those of another kind of thing will begin
/// with its name (`block.tags`): a block and the item that places it have one name.
///
/// ```ron
/// // content/mymod/tests/lab/tools.ron
/// (
///     excludes: [(thing: "mymod:saw", check: "durability.mine", why: "its blocks come with another pack")],
///     scenarios: [(thing: "mymod:wand", check: "durability.use", is: "wand")],
/// )
/// ```
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NotesFile {
    /// What is not to be checked.
    #[serde(default)]
    excludes: Vec<Excluded>,
    /// What a scenario is about: told where the lab has no case of its own.
    #[serde(default)]
    scenarios: Vec<Scenario>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Excluded {
    thing: String,
    check: String,
    why: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Scenario {
    thing: String,
    check: String,
    /// The name of a file of `tests/`, without `.ron`.
    is: String,
}

/// What the files of a pack say, by the thing and the check.
#[derive(Default, Debug)]
pub(super) struct Notes(BTreeMap<(String, String), Outcome>);

impl Notes {
    /// Reads `files`, names and contents, of the pack shown as `dir`, whose scenarios are `scenarios` and which has
    /// these `checks`. Everything that is wrong is told at once.
    pub(super) fn read(
        dir: &str,
        files: &[(String, String)],
        scenarios: &BTreeSet<String>,
        checks: &BTreeSet<(String, String)>,
    ) -> Result<Self, Vec<String>> {
        let (mut notes, mut wrong) = (Self::default(), Vec::new());
        for (name, text) in files {
            let at = format!("{dir}/tests/lab/{name}");
            if !name.ends_with(".ron") {
                wrong.push(format!("{at}: expected a file `<name>.ron`"));
                continue;
            }
            if text.len() > MAX_BYTES {
                wrong.push(format!("{at}: more than {MAX_BYTES} bytes"));
                continue;
            }
            let file: NotesFile = match ron::from_str(text) {
                Ok(file) => file,
                Err(error) => {
                    wrong.push(format!("{at}: {error}"));
                    continue;
                }
            };
            let excluded = file.excludes.into_iter().map(|one| {
                let problem =
                    (one.why.trim().is_empty()).then(|| "a `why` with nothing in it".to_owned());
                ((one.thing, one.check), Outcome::Excluded(one.why), problem)
            });
            let elsewhere = file.scenarios.into_iter().map(|one| {
                let problem = (!scenarios.contains(&one.is))
                    .then(|| format!("no scenario `{dir}/tests/{}.ron`", one.is));
                ((one.thing, one.check), Outcome::Elsewhere(one.is), problem)
            });
            for (of, outcome, problem) in excluded.chain(elsewhere) {
                let (thing, check) = &of;
                let problem = if !checks.contains(&of) {
                    Some("the pack has no such check".to_owned())
                } else if notes.0.contains_key(&of) {
                    Some("noted twice".to_owned())
                } else {
                    problem
                };
                if let Some(problem) = problem {
                    wrong.push(format!("{at}: `{thing}`, `{check}`: {problem}"));
                }
                notes.0.insert(of, outcome);
            }
        }
        if wrong.is_empty() {
            Ok(notes)
        } else {
            Err(wrong)
        }
    }

    /// What is said of the check `check` of `thing`: excluded, or told by a scenario.
    pub(super) fn of(&self, thing: &str, check: &str) -> Option<&Outcome> {
        // The key is two strings: looking it up by two parts of one would take a type of its own.
        self.0.get(&(thing.to_owned(), check.to_owned()))
    }
}
