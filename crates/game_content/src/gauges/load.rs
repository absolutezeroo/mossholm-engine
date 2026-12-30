//! Reads the gauges of a set of packs (`rules/gauges/<name>.ron`, ADR 0086), every error collected.

use std::collections::{BTreeMap, BTreeSet};

use super::{
    AfterDeath, GaugeRules, GaugeTest, MAX_GAUGE_CHANGES, MAX_GAUGE_FILE_BYTES,
    MAX_GAUGE_NAME_BYTES, MAX_GAUGE_STATUSES, MAX_GAUGE_TESTS, MAX_GAUGES, MAX_TEST_DEPTH,
    PackGauges,
};
use crate::{ContentError, LoadError, file_stem, pack::PackManifest, parse_ron_with};

/// One pack's `rules/gauges/` folder as the caller read it.
#[derive(Clone, Copy, Debug)]
pub struct GaugeSource<'a, S> {
    /// The pack's folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `(file name, contents)`.
    pub files: &'a [(S, S)],
}

/// A gauge as its file says it.
struct Written<'a> {
    file: String,
    pack: &'a PackManifest,
    rules: GaugeRules,
}

/// Every gauge of `packs`.
pub fn load_gauges<S: AsRef<str>>(packs: &[GaugeSource<'_, S>]) -> Result<PackGauges, LoadError> {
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
    let given = written.values().map(|one| one.rules.gives.len());
    let given: usize = given.sum();
    if given > MAX_GAUGE_STATUSES {
        let message = format!("{given} statuses given, at most {MAX_GAUGE_STATUSES}");
        errors.push(problem("gauges", message));
    }
    let mut givers: BTreeMap<&str, &str> = BTreeMap::new();
    for one in written.values() {
        for given in &one.rules.gives {
            let status = given.status.as_str();
            if let Err(message) = may_name(one.pack, "status", status) {
                errors.push(problem(&one.file, message));
            } else if let Some(other) = givers.insert(status, &one.file) {
                let message = format!("`gives` the status `{status}`, which {other} gives");
                errors.push(problem(&one.file, message));
            }
        }
        for named in named(&one.rules) {
            if let Err(message) = reachable(one.pack, named) {
                errors.push(problem(&one.file, message));
            } else if !written.contains_key(named) && !broken.contains(named) {
                let message = format!("no loaded pack has the gauge `{named}`");
                errors.push(problem(&one.file, message));
            }
        }
    }
    if errors.is_empty() {
        Ok(PackGauges(
            written
                .into_iter()
                .map(|(name, one)| (name, one.rules))
                .collect(),
        ))
    } else {
        Err(LoadError::Invalid(errors))
    }
}

fn problem(at: &str, message: String) -> ContentError {
    ContentError::Gauge {
        at: at.to_owned(),
        message,
    }
}

fn read(file: &str, text: &str, name: &str) -> Result<GaugeRules, ContentError> {
    if text.len() > MAX_GAUGE_FILE_BYTES {
        let message = format!("{} bytes, at most {MAX_GAUGE_FILE_BYTES}", text.len());
        return Err(problem(file, message));
    }
    if name.len() > MAX_GAUGE_NAME_BYTES {
        let message = format!(
            "the gauge's name `{name}` is {} bytes, at most {MAX_GAUGE_NAME_BYTES}",
            name.len()
        );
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
    let (mut count, mut deepest) = (0_usize, 0_usize);
    for change in &rules.changes {
        if change.each_s == 0 {
            found.push(
                "an `each_s` of 0 changes nothing: at least 0.001, or -0.001 to go down".to_owned(),
            );
        }
        if change.harm.is_some() && change.each_s > 0 {
            found.push("a `harm` is for an `each_s` under 0".to_owned());
        }
    }
    for when in rules.tests() {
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

/// The gauges this one asks about, each once.
fn named(rules: &GaugeRules) -> BTreeSet<&str> {
    let mut names = BTreeSet::new();
    for when in rules.tests() {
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
