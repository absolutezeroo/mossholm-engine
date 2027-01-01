//! Reads the gauges of a set of packs (`rules/gauges/<name>.ron`, ADR 0086), with what packs change of those of others
//! (`rules/gauge_changes/<name>.ron`), every error collected.

use std::collections::{BTreeMap, BTreeSet};

use serde::de::DeserializeOwned;

use super::changes::{Changes, Made};
use super::{
    AfterDeath, GaugeChange, GaugeRules, GaugeStatus, GaugeTest, MAX_GAUGE_CHANGE_NAME_BYTES,
    MAX_GAUGE_CHANGES, MAX_GAUGE_FILE_BYTES, MAX_GAUGE_NAME_BYTES, MAX_GAUGE_STATUSES,
    MAX_GAUGE_TESTS, MAX_GAUGES, MAX_TEST_DEPTH, PackGauges,
};
use crate::{ContentError, LoadError, file_stem, pack::PackManifest, parse_ron_with};

/// One pack's `rules/gauges/` and `rules/gauge_changes/` folders as the caller read them.
#[derive(Clone, Copy, Debug)]
pub struct GaugeSource<'a, S> {
    /// The pack's folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `(file name, contents)`.
    pub files: &'a [(S, S)],
    /// Those of `rules/gauge_changes/`, the same way.
    pub changes: &'a [(S, S)],
}

/// The gauges of a set of packs, and who changed them.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct LoadedGauges {
    pub gauges: PackGauges,
    /// The files of `rules/gauge_changes/` that each changed gauge is made with, by its name.
    pub changed_by: BTreeMap<String, Vec<String>>,
}

/// A gauge as its file says it.
pub(super) struct Written<'a> {
    pub file: String,
    pub pack: &'a PackManifest,
    pub rules: GaugeRules,
}

/// Every gauge of `packs`, as they change it.
pub fn load_gauges<S: AsRef<str>>(packs: &[GaugeSource<'_, S>]) -> Result<LoadedGauges, LoadError> {
    let mut errors = Vec::new();
    let mut written: BTreeMap<String, Written<'_>> = BTreeMap::new();
    // Gauges whose file is there but is not read: what names them is not at fault.
    let mut broken: BTreeSet<String> = BTreeSet::new();
    for pack in packs {
        for (file_name, text) in pack.files {
            let (file_name, text) = (file_name.as_ref(), text.as_ref());
            let file = format!("{}/rules/gauges/{file_name}", pack.dir);
            let Some(stem) = file_stem(file_name, "ron") else {
                errors.push(ContentError::InvalidFileName {
                    file,
                    extension: "ron",
                });
                continue;
            };
            let name = format!("{}:{stem}", pack.manifest.id);
            match read(&file, text, &name) {
                Ok(rules) => {
                    errors.extend(
                        problems(&rules)
                            .into_iter()
                            .map(|message| problem(&file, message)),
                    );
                    let pack = pack.manifest;
                    written.insert(name, Written { file, pack, rules });
                }
                Err(error) => {
                    errors.push(error);
                    broken.insert(name);
                }
            }
        }
    }
    let count = written.len() + broken.len();
    if count > MAX_GAUGES {
        errors.push(problem(
            "gauges",
            format!("{count} gauges, at most {MAX_GAUGES}"),
        ));
    }
    for one in written.values() {
        for given in &one.rules.gives {
            if let Err(message) = may_name(one.pack, "status", &given.status) {
                errors.push(problem(&one.file, message));
            }
        }
        for named in named(one.rules.tests()) {
            if let Err(message) = reachable(one.pack, named) {
                errors.push(problem(&one.file, message));
            } else if !written.contains_key(named) && !broken.contains(named) {
                let message = format!("no loaded pack has the gauge `{named}`");
                errors.push(problem(&one.file, message));
            }
        }
    }
    let changes = Changes::read(packs, &written, &broken, &mut errors);
    let made = changes.made(&written, &mut errors);
    // What no file says alone: a gauge as they all make it, and the gauges together.
    judge_statuses(&written, &made, &mut errors);
    // Once every file is right by itself: what is wrong of one would be told again of all that it changes.
    if errors.is_empty() {
        for (own, one) in written.values().zip(made.values()) {
            if one.changed_by.is_empty() {
                continue;
            }
            let at = format!("{}, changed by {}", own.file, one.changed_by.join(", "));
            let found = problems(&one.rules).into_iter();
            errors.extend(found.map(|message| problem(&at, message)));
        }
    }
    if !errors.is_empty() {
        return Err(LoadError::Invalid(errors));
    }
    let mut loaded = LoadedGauges::default();
    for (name, one) in made {
        if !one.changed_by.is_empty() {
            loaded.changed_by.insert(name.clone(), one.changed_by);
        }
        loaded.gauges.0.insert(name, one.rules);
    }
    Ok(loaded)
}

/// Refuses more statuses given than there may be, and one that two gauges give.
fn judge_statuses(
    written: &BTreeMap<String, Written<'_>>,
    made: &BTreeMap<String, Made>,
    errors: &mut Vec<ContentError>,
) {
    let given: usize = made.values().map(|one| one.rules.gives.len()).sum();
    if given > MAX_GAUGE_STATUSES {
        let files: BTreeSet<&str> = (written.values().zip(made.values()))
            .flat_map(|(own, one)| {
                let given = one.rules.gives.iter();
                given.map(move |given| one.gives.get(&given.status).unwrap_or(&own.file).as_str())
            })
            .collect();
        let files: Vec<&str> = files.into_iter().collect();
        let files = files.join(", ");
        let message = format!("{given} statuses given, at most {MAX_GAUGE_STATUSES}, by {files}");
        errors.push(problem("gauges", message));
    }
    // A change at fault may be what takes a status from one gauge for another: it is told alone.
    let sure = errors.is_empty();
    let mut givers: BTreeMap<&str, (&str, bool)> = BTreeMap::new();
    for (own, one) in written.values().zip(made.values()) {
        for given in &one.rules.gives {
            let status = given.status.as_str();
            let file = one.gives.get(status).unwrap_or(&own.file).as_str();
            let changed = !one.changed_by.is_empty();
            if let Some((other, others)) = givers.insert(status, (file, changed))
                && (sure || !(changed || others))
            {
                let message = format!("`gives` the status `{status}`, which {other} gives");
                errors.push(problem(file, message));
            }
        }
    }
}

pub(super) fn problem(at: &str, message: String) -> ContentError {
    ContentError::Gauge {
        at: at.to_owned(),
        message,
    }
}

fn read(file: &str, text: &str, name: &str) -> Result<GaugeRules, ContentError> {
    if name.len() > MAX_GAUGE_NAME_BYTES {
        let message = format!(
            "the gauge's name `{name}` is {} bytes, at most {MAX_GAUGE_NAME_BYTES}",
            name.len()
        );
        return Err(problem(file, message));
    }
    parsed(file, text)
}

pub(super) fn parsed<T: DeserializeOwned>(file: &str, text: &str) -> Result<T, ContentError> {
    if text.len() > MAX_GAUGE_FILE_BYTES {
        let message = format!("{} bytes, at most {MAX_GAUGE_FILE_BYTES}", text.len());
        return Err(problem(file, message));
    }
    // `implicit_some`: the file writes `when: breathless`, not `Some(breathless)`.
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    parse_ron_with(&options, text).map_err(|error| ContentError::Parse {
        file: file.to_owned(),
        error,
    })
}

/// What one file says that cannot be, by itself.
pub(crate) fn problems(rules: &GaugeRules) -> Vec<String> {
    let mut found = Vec::new();
    let shown = |value: i32| f64::from(value) / 1000.0;
    let bounds = rules.bounds();
    if rules.at_min.is_some()
        && rules.after_death == AfterDeath::Start
        && rules.first() <= rules.min
    {
        found.push("a player would start at its lowest value, where it dies".to_owned());
    }
    if rules.at_min.is_some() && rules.after_death == AfterDeath::Keep {
        found.push(
            "a gauge that kills must start again `after_death`, or it kills again".to_owned(),
        );
    }
    if !bounds.valid() {
        found.push(format!(
            "`min` ({}) must be under `max` ({})",
            shown(rules.min),
            shown(rules.max)
        ));
    }
    if let Some(start) = rules.start
        && !(rules.min..=rules.max).contains(&start)
    {
        found.push(format!(
            "`start` ({}) is not from `min` ({}) to `max` ({})",
            shown(start),
            shown(rules.min),
            shown(rules.max)
        ));
    }
    if rules.changes.len() > MAX_GAUGE_CHANGES {
        found.push(format!(
            "{} changes, at most {MAX_GAUGE_CHANGES}",
            rules.changes.len()
        ));
    }
    let changes: Vec<&GaugeChange> = rules.changes.iter().collect();
    found.extend(entry_problems(&changes, &rules.gives));
    found
}

/// What changes and statuses given say that cannot be, whatever the gauge.
pub(super) fn entry_problems(changes: &[&GaugeChange], gives: &[GaugeStatus]) -> Vec<String> {
    let mut found = Vec::new();
    let mut names = BTreeSet::new();
    for name in changes.iter().filter_map(|change| change.name.as_deref()) {
        let letters = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_';
        if !(1..=MAX_GAUGE_CHANGE_NAME_BYTES).contains(&name.len()) || !name.bytes().all(letters) {
            found.push(format!(
                "`changes`: the name `{name}` is not 1 to {MAX_GAUGE_CHANGE_NAME_BYTES} of `[a-z0-9_]`"
            ));
        }
        if !names.insert(name) {
            found.push(format!("`changes`: two are named `{name}`"));
        }
    }
    let (mut count, mut deepest) = (0_usize, 0_usize);
    for change in changes {
        if change.each_s == 0 {
            found.push(
                "an `each_s` of 0 changes nothing: at least 0.001, or -0.001 to go down".to_owned(),
            );
        }
        if change.harm.is_some() && change.each_s > 0 {
            found.push("a `harm` is for an `each_s` under 0".to_owned());
        }
    }
    let tests = changes.iter().filter_map(|change| change.when.as_ref());
    for when in tests.chain(gives.iter().flat_map(GaugeStatus::tests)) {
        when.walk(1, &mut |test, depth| {
            count += 1;
            deepest = deepest.max(depth);
            match test {
                GaugeTest::Gauge {
                    name,
                    at_least: None,
                    under: None,
                } => found.push(format!(
                    "`gauge(name: \"{name}\")` asks nothing: give it `at_least` or `under`"
                )),
                GaugeTest::All(tests) | GaugeTest::Any(tests) if tests.is_empty() => {
                    found.push("an `all` or an `any` of nothing".to_owned());
                }
                _ => {}
            }
        });
    }
    if count > MAX_GAUGE_TESTS {
        found.push(format!("{count} tests, at most {MAX_GAUGE_TESTS}"));
    }
    if deepest > MAX_TEST_DEPTH {
        found.push(format!(
            "more than {MAX_TEST_DEPTH} tests inside one another"
        ));
    }
    found
}

/// The gauges that `tests` ask about, each once.
pub(super) fn named<'a>(tests: impl Iterator<Item = &'a GaugeTest>) -> BTreeSet<&'a str> {
    let mut names = BTreeSet::new();
    for when in tests {
        when.walk(1, &mut |test, _| {
            if let GaugeTest::Gauge { name, .. } = test {
                names.insert(name.as_str());
            }
        });
    }
    names
}

pub(crate) fn reachable(pack: &PackManifest, name: &str) -> Result<(), String> {
    may_name(pack, "gauge", name)
}

/// Whether `pack` may name `name`, a `what`: its own, or one of a pack it depends on.
pub(crate) fn may_name(pack: &PackManifest, what: &str, name: &str) -> Result<(), String> {
    let Some((namespace, _)) = name
        .split_once(':')
        .filter(|_| game_voxel::registry::is_valid_name(name))
    else {
        return Err(format!("`{name}` is no name of a {what}, `pack:name`"));
    };
    if namespace == pack.id || pack.depends.iter().any(|dep| dep.id == namespace) {
        Ok(())
    } else {
        Err(format!(
            "{what} `{name}`: pack `{}` does not depend on `{namespace}`",
            pack.id
        ))
    }
}
