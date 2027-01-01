//! What changed between two revisions, function by function, and what of it is worth a look.
//!
//! A function is known by where it is written and by its name. One that is no longer there and one that comes
//! with the same code are the same, moved or renamed: its length is no news, and does not disappear either.
//! With most of its lines alone, that is likely and said so. The rest came or went.

mod copies;

use std::collections::{BTreeMap, BTreeSet};

use super::revision::Revision;
use super::scan::{Constant, Function, Struct};
use crate::codemap::Module;
use crate::deps_check::domains;

/// Lines from which a function is long, and how many more, or fewer, make one that already is worth a look.
pub const LONG_FUNCTION: usize = 200;
pub const GROWS_BY: usize = 30;
/// Lines from which any new branch is told: such a function gets there a few lines at a time.
const VERY_LONG_FUNCTION: usize = 400;
/// Blocks in one another from which a line is hard to place. Six functions got there by 2027-01-01.
const DEEP: usize = 6;
const LONG_FILE: usize = 1_200;
const FILE_GROWS_BY: usize = 100;
/// Named fields from which a struct carries a lot around, and how many more are told of one that does.
const WIDE_STRUCT: usize = 15;
const STRUCT_GROWS_BY: usize = 5;
/// Lines of code from which the same code twice is told, and from which two functions are compared line by line.
const TOLD_TWICE: usize = 8;
const COMPARED: usize = 20;
/// Signals in one file, of more than one kind, from which the file itself is the question.
const CROWDED: usize = 3;
/// Lines of code in common, in a hundred, for one function to be likely the other.
const LIKELY: usize = 60;

/// Where a number written in the code may be one that a pack should say: the rules of the game.
const OF_THE_GAME: &[&str] = &["crates/game_server/src/", "crates/game_sim/src/"];
/// What the name of a constant that is no rule begins with: a bound, or the default of a setting.
const BOUNDS: &[&str] = &["DEFAULT_", "MAX_", "MIN_", "MOST_"];

/// What the code is for. The generated files are in neither: they are not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum View {
    Shipped,
    /// Tests, benches, examples, and whatever else the libraries and the binaries do not reach.
    Tests,
}

/// How what was before is known to be what is now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Known {
    ByName,
    /// The same code elsewhere or under another name.
    ByCode,
    /// Most of the same lines: a person says.
    Likely,
}

/// A function that is not as it was: come if there is no `before`, gone if there is no `after`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changed {
    pub before: Option<Measured>,
    pub after: Option<Measured>,
    pub known: Known,
    /// Its comments or its layout alone.
    pub same_code: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Measured {
    pub id: String,
    /// Its name in its file, [`Function::within`].
    pub within: String,
    pub file: String,
    pub line: usize,
    pub view: View,
    pub test: bool,
    pub lines: usize,
    pub branches: usize,
    pub depth: usize,
}

/// How much a signal asks. None makes the command fail: what is refused is refused by a rule, elsewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// True, and perhaps of no interest.
    Info,
    /// To look at, then mended or answered in the message of the commit.
    Review,
    /// Several things meet at one place.
    Important,
}

/// Something to look at. It is no verdict: long code may be the clearest there is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signal {
    pub kind: &'static str,
    pub level: Level,
    /// The whole name of what it is about, or its file.
    pub of: String,
    /// `file:line`, or a file.
    pub at: String,
    pub what: String,
    /// `false` when it rests on a likeness.
    pub sure: bool,
}

/// A link between two domains of a crate that was not there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewLink {
    pub krate: String,
    pub from: String,
    pub to: String,
    /// Whether each of the two did not exist: a domain that comes has links, all of them new.
    pub from_new: bool,
    pub to_new: bool,
    /// The modules that make it, `a -> b`.
    pub modules: Vec<String>,
    /// The functions of those modules that got more branches in the same change, the most first: a rule may have
    /// come with it. Not those of a file that is new, which is written for that.
    pub grown: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Comparison {
    pub functions: Vec<Changed>,
    pub signals: Vec<Signal>,
    pub links: Vec<NewLink>,
    /// What was not read or could not be told: never counted as nothing.
    pub unknown: Vec<String>,
}

impl Comparison {
    /// Raises the signals that meet at one place, and puts those that ask the most first. Once all are there.
    pub fn rank(&mut self) {
        let asks: Vec<(&str, &str, &str)> = (self.signals.iter())
            .filter(|signal| signal.level == Level::Review)
            .map(|signal| (signal.kind, signal.of.as_str(), file_of(&signal.at)))
            .collect();
        let meets = |signal: &Signal| {
            // Two kinds about one thing.
            let twice = (asks.iter()).any(|(kind, of, _)| *of == signal.of && *kind != signal.kind);
            // A function that grows as its module first names another domain: whose rule came?
            let rule = format!("{}, ", signal.of);
            let linked = (self.links.iter())
                .filter(|link| !link.from_new && !link.to_new)
                .any(|link| link.grown.iter().any(|grown| grown.starts_with(&rule)));
            // A file that gathers them.
            let file = file_of(&signal.at);
            let here = || asks.iter().filter(|(.., other)| *other == file);
            let crowded =
                here().count() >= CROWDED && here().any(|(kind, ..)| *kind != signal.kind);
            twice || linked || crowded
        };
        let raised: Vec<bool> = (self.signals.iter())
            .map(|signal| signal.level == Level::Review && meets(signal))
            .collect();
        for (signal, raised) in self.signals.iter_mut().zip(raised) {
            if raised {
                signal.level = Level::Important;
            }
        }
        // Stable: in the order they were found within a level.
        self.signals
            .sort_by_key(|signal| std::cmp::Reverse(signal.level));
    }
}

/// The file of a place, `file:line` or a file.
fn file_of(at: &str) -> &str {
    at.split_once(':').map_or(at, |(file, _)| file)
}

/// Something read in a file, with its whole name.
struct Named<'a, T> {
    id: String,
    file: &'a str,
    view: View,
    of: &'a T,
}

/// A revision's functions, structs and constants, by their whole names.
struct Names<'a> {
    functions: Vec<Named<'a, Function>>,
    structs: Vec<Named<'a, Struct>>,
    constants: Vec<Named<'a, Constant>>,
    views: BTreeMap<&'a str, View>,
}

impl<'a> Names<'a> {
    fn of(revision: &'a Revision) -> Self {
        let mut modules: BTreeMap<&str, &Module> = BTreeMap::new();
        for module in &revision.map.modules {
            // A file that two targets share is the first one's.
            modules.entry(&module.file).or_insert(module);
        }
        let mut names = Self {
            functions: Vec::new(),
            structs: Vec::new(),
            constants: Vec::new(),
            views: BTreeMap::new(),
        };
        for (file, source) in &revision.files {
            let module = modules.get(file.as_str());
            let place = module.map_or_else(
                || file.trim_end_matches(".rs").to_owned(),
                |module| module.name(),
            );
            let shipped = if module.is_some() {
                View::Shipped
            } else {
                View::Tests
            };
            names.views.insert(file, shipped);
            let id = |inside: &[String], name: &str| {
                let mut id = place.clone();
                for step in inside.iter().map(String::as_str).chain([name]) {
                    id.push_str("::");
                    id.push_str(step);
                }
                id
            };
            let view = |for_tests: bool| if for_tests { View::Tests } else { shipped };
            names
                .functions
                .extend(source.scan.functions.iter().map(|of| Named {
                    id: id(&of.inside, &of.name),
                    file,
                    view: view(of.for_tests),
                    of,
                }));
            names
                .structs
                .extend(source.scan.structs.iter().map(|of| Named {
                    id: id(&of.inside, &of.name),
                    file,
                    view: view(of.for_tests),
                    of,
                }));
            names
                .constants
                .extend(source.scan.constants.iter().map(|of| Named {
                    id: id(&of.inside, &of.name),
                    file,
                    view: view(of.for_tests),
                    of,
                }));
        }
        names
    }
}

pub fn compare(before: &Revision, after: &Revision) -> Comparison {
    let (old, new) = (Names::of(before), Names::of(after));
    let mut found = Comparison::default();
    pair(&old.functions, &new.functions, &mut found);
    found.signals = long_functions(&found.functions);
    found.signals.extend(deep_functions(&found.functions));
    found.signals.extend(long_files(before, after, &new));
    found
        .signals
        .extend(wide_structs(&old.structs, &new.structs));
    found
        .signals
        .extend(new_numbers(&old.constants, &new.constants));
    let twice = told_twice(&found.functions, &new.functions);
    found.signals.extend(twice);
    let copied = copies::copied_runs(&found.functions, &old.functions, &new.functions);
    found.signals.extend(copied);
    found.links = new_links(before, after, &found.functions);
    for (file, source) in &after.files {
        let same = (before.files.get(file)).is_some_and(|was| was.text == source.text);
        // Of the files the change touches: the others are as unknown as they were.
        for unknown in source.scan.unknown.iter().filter(|_| !same) {
            let told = format!("{file}:{}: {}", unknown.line, unknown.what);
            found.unknown.push(told);
        }
    }
    found
}

fn measured(named: &Named<'_, Function>) -> Measured {
    Measured {
        id: named.id.clone(),
        within: named.of.within(),
        file: named.file.to_owned(),
        line: named.of.first,
        view: named.view,
        test: named.of.test,
        lines: named.of.lines(),
        branches: named.of.branches,
        depth: named.of.depth,
    }
}

/// Puts in `found` the functions that are not as they were.
fn pair(before: &[Named<'_, Function>], after: &[Named<'_, Function>], found: &mut Comparison) {
    // Several of one name: one for each system, or for each feature.
    type Homonyms<'a, 'b> = [Vec<&'b Named<'a, Function>>; 2];
    let mut names: BTreeMap<&str, Homonyms<'_, '_>> = BTreeMap::new();
    for (side, functions) in [before, after].into_iter().enumerate() {
        for function in functions {
            names.entry(&function.id).or_default()[side].push(function);
        }
    }
    let mut same = Vec::new();
    let (mut gone, mut come) = (Vec::new(), Vec::new());
    for (id, [old, new]) in names {
        if old.is_empty() {
            come.extend(new);
        } else if new.is_empty() {
            gone.extend(old);
        } else if old.len() == new.len() {
            same.extend(old.into_iter().zip(new));
        } else {
            let (old, new) = (old.len(), new.len());
            let told =
                format!("{id}: {old} functions of that name before and {new} after, not compared");
            found.unknown.push(told);
        }
    }
    for (old, new) in same {
        let same_code = old.of.body == new.of.body;
        // The name says the same: a line of comment more or less is a change of its own.
        if !same_code || old.of.lines() != new.of.lines() {
            found.functions.push(Changed {
                before: Some(measured(old)),
                after: Some(measured(new)),
                known: Known::ByName,
                same_code,
            });
        }
    }
    // One of a few lines is often written twice: its name must say the same.
    let is_moved = |old: &Named<'_, Function>, new: &Named<'_, Function>| {
        old.of.body == new.of.body
            && (old.of.name == new.of.name || new.of.code.len() >= TOLD_TWICE)
    };
    take_pairs(&mut gone, &mut come, |old, new| {
        // The one of the same name first.
        is_moved(old, new).then(|| 1 + usize::from(old.of.name == new.of.name))
    })
    .into_iter()
    .chain(take_pairs(&mut gone, &mut come, |old, new| {
        let long = |of: &Function| of.code.len() >= COMPARED;
        let common = (long(old.of) && long(new.of)).then(|| in_common(&old.of.code, &new.of.code));
        common.filter(|&common| common >= LIKELY)
    }))
    .for_each(|(old, new)| {
        let same_code = old.of.body == new.of.body;
        found.functions.push(Changed {
            before: Some(measured(old)),
            after: Some(measured(new)),
            known: if same_code {
                Known::ByCode
            } else {
                Known::Likely
            },
            same_code,
        });
    });
    let alone = |before: Option<Measured>, after: Option<Measured>| Changed {
        before,
        after,
        known: Known::ByName,
        same_code: false,
    };
    (found.functions).extend(come.into_iter().map(|new| alone(None, Some(measured(new)))));
    (found.functions).extend(gone.into_iter().map(|old| alone(Some(measured(old)), None)));
}

/// Takes out of both lists each of `come` with the one of `gone` it is most like, by what `like` says.
fn take_pairs<T: Copy>(
    gone: &mut Vec<T>,
    come: &mut Vec<T>,
    like: impl Fn(T, T) -> Option<usize>,
) -> Vec<(T, T)> {
    let mut pairs = Vec::new();
    come.retain(|&new| {
        let likeness = (gone.iter().enumerate())
            .filter_map(|(place, &old)| Some((like(old, new)?, std::cmp::Reverse(place))))
            .max();
        let Some((_, std::cmp::Reverse(place))) = likeness else {
            return true;
        };
        pairs.push((gone.remove(place), new));
        false
    });
    pairs
}

/// The lines that both have, in a hundred of the longer.
fn in_common(a: &[u64], b: &[u64]) -> usize {
    let mut left: BTreeMap<u64, usize> = BTreeMap::new();
    for &line in a {
        *left.entry(line).or_default() += 1;
    }
    let common = (b.iter())
        .filter(|&line| match left.get_mut(line) {
            Some(count) if *count > 0 => {
                *count -= 1;
                true
            }
            _ => false,
        })
        .count();
    common * 100 / a.len().max(b.len()).max(1)
}

fn long_functions(functions: &[Changed]) -> Vec<Signal> {
    let told = |changed: &Changed| {
        let now = changed.after.as_ref()?;
        if now.view != View::Shipped || now.lines <= LONG_FUNCTION {
            return None;
        }
        let (id, lines) = (&now.id, now.lines);
        let (level, what) = match &changed.before {
            None => (Level::Review, format!("`{id}` is new, and {lines} lines")),
            Some(was) => {
                let before = was.lines;
                let name = if was.id == *id {
                    format!("`{id}`")
                } else {
                    format!("`{id}`, which was `{}`,", was.id)
                };
                let branches = match (changed.same_code, was.branches, now.branches) {
                    (true, ..) => "its code did not change".to_owned(),
                    (false, was, now) => format!("branches {was} -> {now}"),
                };
                if before <= LONG_FUNCTION {
                    // By its comments alone it is no harder to follow.
                    let level = if changed.same_code {
                        Level::Info
                    } else {
                        Level::Review
                    };
                    let what = format!(
                        "{name} goes past {LONG_FUNCTION} lines: {before} -> {lines}, {branches}"
                    );
                    (level, what)
                } else if !changed.same_code
                    && (lines >= before + GROWS_BY
                        || (before >= VERY_LONG_FUNCTION && now.branches > was.branches))
                {
                    let what =
                        format!("{name} was long and grows: {before} -> {lines} lines, {branches}");
                    (Level::Review, what)
                } else if changed.known != Known::ByName || !(changed.same_code || is_cut(was, now))
                {
                    // Nothing is asked, and it is not forgotten.
                    let what =
                        format!("{name} is still long: {before} -> {lines} lines, {branches}");
                    (Level::Info, what)
                } else {
                    return None;
                }
            }
        };
        Some(Signal {
            kind: "long function",
            level,
            of: id.clone(),
            at: format!("{}:{}", now.file, now.line),
            what,
            sure: changed.known != Known::Likely,
        })
    };
    functions.iter().filter_map(told).collect()
}

fn is_cut(was: &Measured, now: &Measured) -> bool {
    now.lines + GROWS_BY <= was.lines
}

/// The functions whose blocks get very deep in one another.
fn deep_functions(functions: &[Changed]) -> Vec<Signal> {
    let told = |changed: &Changed| {
        let now = changed.after.as_ref()?;
        let was = changed.before.as_ref().map(|was| was.depth);
        if now.view != View::Shipped || now.depth < DEEP || was.is_some_and(|was| was >= now.depth)
        {
            return None;
        }
        let was = was.map_or_else(|| "new".to_owned(), |was| was.to_string());
        Some(Signal {
            kind: "deep nesting",
            level: Level::Review,
            of: now.id.clone(),
            at: format!("{}:{}", now.file, now.line),
            what: format!(
                "`{}`, blocks in one another: {was} -> {}",
                now.id, now.depth
            ),
            sure: changed.known != Known::Likely,
        })
    };
    functions.iter().filter_map(told).collect()
}

/// The long functions that lost lines: what a change meant to cut shows that it did.
pub fn got_shorter(functions: &[Changed]) -> impl Iterator<Item = String> {
    functions.iter().filter_map(|changed| {
        let (was, now) = (changed.before.as_ref()?, changed.after.as_ref()?);
        let shipped = was.view == View::Shipped && was.lines > LONG_FUNCTION;
        (shipped && is_cut(was, now)).then(|| {
            let (before, after) = (was.lines, now.lines);
            let (had, has) = (was.branches, now.branches);
            format!(
                "`{}`: {before} -> {after} lines, branches {had} -> {has}",
                now.id
            )
        })
    })
}

fn long_files(before: &Revision, after: &Revision, names: &Names<'_>) -> Vec<Signal> {
    let mut signals = Vec::new();
    for (file, source) in &after.files {
        let lines = source.text.lines().count();
        let was = before.files.get(file).map(|was| was.text.lines().count());
        let grew = was.is_none_or(|was| was <= LONG_FILE || lines >= was + FILE_GROWS_BY);
        let shipped = names.views.get(file.as_str()) == Some(&View::Shipped);
        if !shipped || lines <= LONG_FILE || !grew {
            continue;
        }
        let of_file = names.functions.iter().filter(|named| named.file == file);
        let longest = (of_file.clone())
            .filter(|named| named.view == View::Shipped)
            .max_by_key(|named| named.of.lines());
        let longest = longest.map_or_else(
            || "no function".to_owned(),
            |named| format!("longest function `{}`, {}", named.of.name, named.of.lines()),
        );
        let tests: usize = of_file
            .filter(|named| named.of.test)
            .map(|named| named.of.lines())
            .sum();
        let tests = match tests {
            0 => String::new(),
            tests => format!(", {tests} of them tests"),
        };
        let was = was.map_or_else(|| "new".to_owned(), |was| was.to_string());
        signals.push(Signal {
            kind: "long file",
            level: Level::Info,
            of: file.clone(),
            at: file.clone(),
            what: format!("{was} -> {lines} lines{tests}; {longest}"),
            sure: true,
        });
    }
    signals
}

/// Everything moved into one value would leave short functions behind: its fields tell it.
fn wide_structs(before: &[Named<'_, Struct>], after: &[Named<'_, Struct>]) -> Vec<Signal> {
    let known: BTreeMap<&str, usize> = (before.iter())
        .map(|named| (named.id.as_str(), named.of.fields))
        .collect();
    let mut signals = Vec::new();
    for named in after.iter().filter(|named| named.view == View::Shipped) {
        let (id, fields) = (&named.id, named.of.fields);
        let was = known.get(id.as_str()).copied();
        let grew = was.is_none_or(|was| was < WIDE_STRUCT || fields >= was + STRUCT_GROWS_BY);
        if fields < WIDE_STRUCT || !grew {
            continue;
        }
        let what = match was {
            Some(was) => format!("`{id}` has more fields: {was} -> {fields}"),
            None => format!("`{id}` is new under that name, with {fields} fields"),
        };
        signals.push(Signal {
            kind: "wide struct",
            level: Level::Review,
            of: id.clone(),
            at: format!("{}:{}", named.file, named.of.first),
            what,
            sure: true,
        });
    }
    signals
}

/// The numbers a change writes in the code of the game's rules: a pack cannot say another one. One whose value
/// changed, or that moved with its value, was there before.
fn new_numbers(before: &[Named<'_, Constant>], after: &[Named<'_, Constant>]) -> Vec<Signal> {
    let known: BTreeSet<&str> = before.iter().map(|named| named.id.as_str()).collect();
    let values: BTreeSet<(&str, &str)> = (before.iter())
        .map(|named| (named.of.name.as_str(), named.of.value.as_str()))
        .collect();
    let is_rule = |named: &&Named<'_, Constant>| {
        named.view == View::Shipped
            && OF_THE_GAME.iter().any(|of| named.file.starts_with(of))
            && !BOUNDS.iter().any(|bound| named.of.name.starts_with(bound))
    };
    (after.iter().filter(is_rule))
        .filter(|named| !known.contains(named.id.as_str()))
        .filter(|named| !values.contains(&(named.of.name.as_str(), named.of.value.as_str())))
        .map(|named| Signal {
            kind: "number in the code",
            level: Level::Review,
            of: named.id.clone(),
            at: format!("{}:{}", named.file, named.of.first),
            what: format!(
                "`{}` = {}: no pack can say another (docs/MODDING_SURFACE.md)",
                named.id, named.of.value
            ),
            sure: true,
        })
        .collect()
}

/// The functions the change wrote, each by its file and its line.
fn written(functions: &[Changed]) -> BTreeSet<(&str, usize)> {
    (functions.iter())
        .filter(|changed| !changed.same_code)
        .filter_map(|changed| changed.after.as_ref())
        .map(|now| (now.file.as_str(), now.line))
        .collect()
}

/// The functions the change wrote whose code is another's too.
fn told_twice(functions: &[Changed], after: &[Named<'_, Function>]) -> Vec<Signal> {
    let written = written(functions);
    let mut by_code: BTreeMap<u64, Vec<&Named<'_, Function>>> = BTreeMap::new();
    for named in after {
        if named.view == View::Shipped && named.of.code.len() >= TOLD_TWICE {
            by_code.entry(named.of.body).or_default().push(named);
        }
    }
    let is_written =
        |named: &&&Named<'_, Function>| written.contains(&(named.file, named.of.first));
    let mut signals = Vec::new();
    for same in by_code.values().filter(|same| same.len() > 1) {
        let Some(new) = same.iter().find(is_written) else {
            continue;
        };
        let others: Vec<String> = (same.iter())
            .filter(|other| (other.file, other.of.first) != (new.file, new.of.first))
            .map(|other| format!("`{}` ({}:{})", other.id, other.file, other.of.first))
            .collect();
        signals.push(Signal {
            kind: "same code twice",
            level: Level::Review,
            of: new.id.clone(),
            at: format!("{}:{}", new.file, new.of.first),
            what: format!("`{}` is, word for word, {}", new.id, others.join(", ")),
            sure: true,
        });
    }
    signals
}

fn new_links(before: &Revision, after: &Revision, functions: &[Changed]) -> Vec<NewLink> {
    let known = domains::links(&before.map);
    let were: BTreeSet<(&str, &str)> = (before.map.modules.iter())
        .filter_map(domains::domain)
        .collect();
    let mut links = Vec::new();
    for link in domains::links(&after.map) {
        if known.contains(&link) {
            continue;
        }
        let (krate, from, to) = link;
        let is = |module: &Module, domain: &str| {
            domains::domain(module) == Some((krate.as_str(), domain))
        };
        let mut modules = Vec::new();
        let mut files = BTreeSet::new();
        for &(one, other) in after.map.edges.keys() {
            let ends = (after.map.modules.get(one)).zip(after.map.modules.get(other));
            if let Some((one, other)) = ends
                && is(one, &from)
                && is(other, &to)
            {
                modules.push(format!("{} -> {}", one.name(), other.name()));
                files.insert(one.file.as_str());
            }
        }
        files.retain(|&file| before.files.contains_key(file));
        let mut grown: Vec<(usize, String)> = (functions.iter())
            .filter_map(|changed| {
                let now = changed.after.as_ref()?;
                let was = changed.before.as_ref().map_or(0, |was| was.branches);
                let grew = now.branches > was && now.view == View::Shipped;
                (grew && files.contains(now.file.as_str())).then(|| {
                    let told = format!("{}, branches {was} -> {}", now.id, now.branches);
                    (now.branches - was, told)
                })
            })
            .collect();
        // Stable: in the order of their names when as many came.
        grown.sort_by_key(|&(more, _)| std::cmp::Reverse(more));
        let [from_new, to_new] =
            [&from, &to].map(|domain| !were.contains(&(krate.as_str(), domain.as_str())));
        links.push(NewLink {
            krate,
            from,
            to,
            from_new,
            to_new,
            modules,
            grown: grown.into_iter().map(|(_, told)| told).collect(),
        });
    }
    links
}

#[cfg(test)]
pub(super) mod tests;
