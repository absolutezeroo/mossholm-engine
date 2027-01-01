//! The report, as it is printed and as it is written in `target/quality/diff.json`.

use std::collections::BTreeMap;
use std::fmt;

use super::compare::{Changed, Comparison, Known, Level, Measured, NewLink, View, got_shorter};
use super::cycles::{Change, Cycle, Group};
use super::revision::Dependency;
use super::scan;
use crate::json::Json;

/// The version of the file.
const FORMAT: u32 = 2;
/// Lines of a list that are printed: the file has them all.
const PRINTED: usize = 20;
/// Domains of a group that was there, and functions beside a link, that are printed by name.
const NAMED_DOMAINS: usize = 8;
const NAMED_FUNCTIONS: usize = 3;

/// The files that changed and are not measured.
#[derive(Debug, Default)]
pub struct Others {
    pub generated: Vec<String>,
    /// How many, by extension.
    pub unread: BTreeMap<String, usize>,
}

#[derive(Debug)]
pub struct Report {
    /// What was asked for, and the commit compared from.
    pub base: String,
    pub from: String,
    pub head: String,
    pub comparison: Comparison,
    pub cycles: Vec<Cycle>,
    pub opened: Vec<Group>,
    pub new_dependencies: Vec<Dependency>,
    pub gone_dependencies: Vec<Dependency>,
    /// What to run the tests of.
    pub packages: Vec<String>,
    pub others: Others,
}

/// How many functions of a view came, went, moved, and changed.
#[derive(Debug, Default, PartialEq, Eq)]
struct Counts {
    come: usize,
    gone: usize,
    moved: usize,
    likely: usize,
    changed: usize,
    /// Of the changed ones, those whose code is the same.
    comments: usize,
}

impl Counts {
    fn of(functions: &[Changed], view: View) -> Self {
        let mut counts = Self::default();
        for changed in functions {
            if side(changed).is_none_or(|side| side.view != view) {
                continue;
            }
            let count = match (&changed.before, &changed.after, changed.known) {
                (None, ..) => &mut counts.come,
                (_, None, _) => &mut counts.gone,
                (_, _, Known::ByCode) => &mut counts.moved,
                (_, _, Known::Likely) => &mut counts.likely,
                (_, _, Known::ByName) => &mut counts.changed,
            };
            *count += 1;
            if changed.same_code && changed.known == Known::ByName {
                counts.comments += 1;
            }
        }
        counts
    }
}

impl fmt::Display for Counts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            come,
            gone,
            moved,
            likely,
            changed,
            comments,
        } = self;
        write!(
            f,
            "{come} new, {gone} gone, {changed} changed ({comments} in comments or layout alone), \
             {moved} moved or renamed, {likely} likely so"
        )
    }
}

/// The function as it is now, or as it was if it is gone.
fn side(changed: &Changed) -> Option<&Measured> {
    changed.after.as_ref().or(changed.before.as_ref())
}

impl Report {
    /// The tests that are gone.
    fn gone_tests(&self) -> impl Iterator<Item = &Measured> {
        (self.comparison.functions.iter())
            .filter(|changed| changed.after.is_none())
            .filter_map(|changed| changed.before.as_ref())
            .filter(|was| was.test)
    }

    /// The groups the change made or widened, then those it left.
    fn cycles(&self, changed: bool) -> impl Iterator<Item = &Cycle> {
        (self.cycles.iter()).filter(move |cycle| (cycle.change != Change::Same) == changed)
    }
}

fn level(level: Level) -> &'static str {
    match level {
        Level::Info => "INFO",
        Level::Review => "REVIEW",
        Level::Important => "IMPORTANT",
    }
}

/// A title, then its lines, the first [`PRINTED`] of them; nothing without any.
fn list(
    f: &mut fmt::Formatter<'_>,
    title: &str,
    lines: impl IntoIterator<Item = String>,
) -> fmt::Result {
    let lines: Vec<String> = lines.into_iter().collect();
    if lines.is_empty() {
        return Ok(());
    }
    writeln!(f, "\n{title} ({})", lines.len())?;
    for line in lines.iter().take(PRINTED) {
        writeln!(f, "  {line}")?;
    }
    if lines.len() > PRINTED {
        writeln!(f, "  ... and {} more in the file", lines.len() - PRINTED)?;
    }
    Ok(())
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            base,
            from,
            head,
            comparison,
            ..
        } = self;
        writeln!(
            f,
            "{head} against {base}, from {} (scan {})",
            from.get(..12).unwrap_or(from),
            scan::VERSION
        )?;
        let of = |view| Counts::of(&comparison.functions, view);
        writeln!(f, "  shipped functions: {}", of(View::Shipped))?;
        writeln!(f, "  tests and tools:   {}", of(View::Tests))?;

        let signals = comparison.signals.iter().map(|signal| {
            let likely = if signal.sure {
                ""
            } else {
                " (likely the same function)"
            };
            let level = level(signal.level);
            format!(
                "{level:<9} {}: {}: {}{likely}",
                signal.at, signal.kind, signal.what
            )
        });
        list(f, "To look at, no verdict", signals)?;
        let shorter = got_shorter(&comparison.functions);
        list(f, "Long functions that got shorter", shorter)?;
        let cycles = self.cycles(true).map(told);
        list(f, "Domains that now lead back to one another", cycles)?;
        list(f, "New domains", new_domains(&comparison.links))?;
        let links = comparison.links.iter();
        let links = links.filter(|link| !link.from_new && !link.to_new);
        list(f, "New links between domains", links.map(link))?;
        let dependency = |(from, to, kind): &Dependency| format!("{from} -> {to} ({kind})");
        let new = self.new_dependencies.iter().map(dependency);
        list(f, "New dependencies", new)?;
        let gone = self.gone_dependencies.iter().map(dependency);
        list(f, "Dependencies gone", gone)?;
        let gone = self.gone_tests().map(|was| was.id.clone());
        list(f, "Tests gone", gone)?;
        list(
            f,
            "Unknown, not counted as nothing",
            comparison.unknown.clone(),
        )?;

        let known = self.cycles(false).map(|cycle| {
            let inside = match cycle.new_links.len() {
                0 => String::new(),
                new => format!(", {new} more links inside"),
            };
            let (krate, members) = (&cycle.group.krate, cycle.group.members.len());
            if members > NAMED_DOMAINS {
                format!("{krate}: {members} domains{inside}")
            } else {
                format!("{}{inside}", group(&cycle.group))
            }
        });
        list(f, "Domains that led back to one another before", known)?;
        list(
            f,
            "Domains that no longer all do",
            self.opened.iter().map(group),
        )?;

        let unread: Vec<String> = (self.others.unread.iter())
            .map(|(kind, count)| format!("{count} {kind}"))
            .collect();
        if !unread.is_empty() {
            writeln!(f, "\nChanged and not read: {}", unread.join(", "))?;
        }
        if !self.others.generated.is_empty() {
            let count = self.others.generated.len();
            writeln!(f, "\nGenerated files that changed: {count}, not read")?;
        }
        if !self.packages.is_empty() {
            let packages: Vec<String> = (self.packages.iter())
                .map(|package| format!("package({package})"))
                .collect();
            writeln!(
                f,
                "\nTo test: cargo nextest run --workspace --locked -E '{}'",
                packages.join(" + ")
            )?;
        }
        writeln!(
            f,
            "\nWhat must hold is judged apart: cargo xtask deps-check, clippy, the tests."
        )
    }
}

fn group(group: &Group) -> String {
    let members: Vec<&str> = group.members.iter().map(String::as_str).collect();
    format!("{}: {}", group.krate, members.join(", "))
}

fn told(cycle: &Cycle) -> String {
    let names = |names: &std::collections::BTreeSet<String>| {
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        names.join(", ")
    };
    let krate = &cycle.group.krate;
    let mut told = match &cycle.change {
        Change::Same => group(&cycle.group),
        Change::New => format!("{krate}: new: {}", names(&cycle.group.members)),
        Change::Grew(added) => format!("{krate}: a known group now has {} too", names(added)),
        Change::Joined(groups) => {
            let groups: Vec<String> = groups.iter().map(names).collect();
            format!(
                "{krate}: joins groups that were apart: {}",
                groups.join(" | ")
            )
        }
    };
    if !cycle.way.is_empty() {
        // The first link of the way is the one that closes it.
        told.push_str(&format!("; {}", cycle.way.join(" -> ")));
    }
    if cycle.is_pair() {
        told.push_str("; a pair, which deps-check judges");
    }
    if let Some((new, gone)) = &cycle.maybe_renamed {
        told.push_str(&format!(
            "; in doubt: {} may be one of those gone, renamed ({})",
            names(new),
            names(gone)
        ));
    }
    told
}

/// Each domain that comes, on one line: what it names, and what names it.
fn new_domains(links: &[NewLink]) -> Vec<String> {
    let mut domains: BTreeMap<(&str, &str), [Vec<&str>; 2]> = BTreeMap::new();
    for link in links {
        let (krate, from, to) = (link.krate.as_str(), link.from.as_str(), link.to.as_str());
        if link.from_new {
            domains.entry((krate, from)).or_default()[0].push(to);
        }
        if link.to_new {
            domains.entry((krate, to)).or_default()[1].push(from);
        }
    }
    let told = |((krate, domain), [names, named_by]): ((&str, &str), [Vec<&str>; 2])| {
        let mut told = format!("{krate}: {domain}");
        for (what, others) in [("names", names), ("is named by", named_by)] {
            if !others.is_empty() {
                told.push_str(&format!("; {what} {}", others.join(", ")));
            }
        }
        told
    };
    domains.into_iter().map(told).collect()
}

fn link(link: &NewLink) -> String {
    let NewLink {
        krate,
        from,
        to,
        modules,
        grown,
        ..
    } = link;
    let mut told = format!("{krate}: {from} -> {to}, by {}", modules.join(", "));
    if !grown.is_empty() {
        let named = &grown[..grown.len().min(NAMED_FUNCTIONS)];
        told.push_str(&format!(
            "; whose rule is it, `{from}`'s or `{to}`'s? {}",
            named.join("; ")
        ));
        if grown.len() > named.len() {
            told.push_str(&format!("; and {} more", grown.len() - named.len()));
        }
    }
    told
}

/// What is written when there is nothing to compare with: no empty list, which would say that nothing was found.
pub fn incomplete(base: &str, why: &str) -> String {
    object([
        ("format", number(FORMAT as usize)),
        ("complete", Json::Bool(false)),
        ("base", text(base)),
        ("why", text(why)),
    ])
    .to_json()
}

impl Report {
    pub fn to_json(&self) -> String {
        let Self {
            base,
            from,
            head,
            comparison,
            cycles,
            opened,
            new_dependencies,
            gone_dependencies,
            packages,
            others,
        } = self;
        let signals = comparison.signals.iter().map(|signal| {
            object([
                ("kind", text(signal.kind)),
                ("level", text(level(signal.level))),
                ("of", text(&signal.of)),
                ("at", text(&signal.at)),
                ("what", text(&signal.what)),
                ("sure", Json::Bool(signal.sure)),
            ])
        });
        let links = comparison.links.iter().map(|link| {
            object([
                ("crate", text(&link.krate)),
                ("from", text(&link.from)),
                ("to", text(&link.to)),
                ("from_new", Json::Bool(link.from_new)),
                ("to_new", Json::Bool(link.to_new)),
                ("modules", texts(&link.modules)),
                ("grown", texts(&link.grown)),
            ])
        });
        let dependencies = |list: &[Dependency]| {
            array(list.iter().map(|(from, to, kind)| {
                object([("from", text(from)), ("to", text(to)), ("kind", text(kind))])
            }))
        };
        let unread = (others.unread.iter())
            .map(|(kind, &count)| (kind.clone(), number(count)))
            .collect();
        object([
            ("format", number(FORMAT as usize)),
            ("scan", number(scan::VERSION as usize)),
            ("complete", Json::Bool(true)),
            ("base", text(base)),
            ("from", text(from)),
            ("head", text(head)),
            ("signals", array(signals)),
            ("cycles", array(cycles.iter().map(cycle_json))),
            ("opened", array(opened.iter().map(group_json))),
            ("new_links", array(links)),
            ("new_dependencies", dependencies(new_dependencies)),
            ("gone_dependencies", dependencies(gone_dependencies)),
            (
                "functions",
                array(comparison.functions.iter().map(function_json)),
            ),
            ("unknown", texts(&comparison.unknown)),
            ("generated", texts(&others.generated)),
            ("not_read", Json::Object(unread)),
            ("to_test", texts(packages)),
        ])
        .to_json()
    }
}

fn function_json(changed: &Changed) -> Json {
    let measured = |side: &Option<Measured>| {
        side.as_ref().map_or(Json::Null, |side| {
            object([
                ("id", text(&side.id)),
                ("file", text(&side.file)),
                ("line", number(side.line)),
                ("lines", number(side.lines)),
                ("branches", number(side.branches)),
                ("depth", number(side.depth)),
                ("test", Json::Bool(side.test)),
            ])
        })
    };
    let view = match side(changed).map(|side| side.view) {
        Some(View::Shipped) => "shipped",
        Some(View::Tests) | None => "tests",
    };
    let known = match changed.known {
        Known::ByName => "name",
        Known::ByCode => "code",
        Known::Likely => "likely",
    };
    object([
        ("view", text(view)),
        ("known_by", text(known)),
        ("same_code", Json::Bool(changed.same_code)),
        ("before", measured(&changed.before)),
        ("after", measured(&changed.after)),
    ])
}

fn group_json(group: &Group) -> Json {
    object([
        ("crate", text(&group.krate)),
        ("members", texts(&group.members)),
    ])
}

fn cycle_json(cycle: &Cycle) -> Json {
    let change = match cycle.change {
        Change::Same => "same",
        Change::New => "new",
        Change::Grew(_) => "grew",
        Change::Joined(_) => "joined",
    };
    let links = (cycle.new_links.iter()).map(|(from, to)| format!("{from} -> {to}"));
    let links: Vec<String> = links.collect();
    object([
        ("group", group_json(&cycle.group)),
        ("change", text(change)),
        ("new_links", texts(&links)),
        ("way", texts(&cycle.way)),
        ("in_doubt", Json::Bool(cycle.maybe_renamed.is_some())),
        ("told", text(&told(cycle))),
    ])
}

fn object<const N: usize>(members: [(&str, Json); N]) -> Json {
    let members = members.map(|(key, value)| (key.to_owned(), value));
    Json::Object(members.into())
}

fn array(items: impl IntoIterator<Item = Json>) -> Json {
    Json::Array(items.into_iter().collect())
}

fn texts<'a>(items: impl IntoIterator<Item = &'a String>) -> Json {
    array(items.into_iter().map(|item| text(item)))
}

fn text(text: &str) -> Json {
    Json::String(text.to_owned())
}

fn number(count: usize) -> Json {
    Json::Number(count as f64)
}

#[cfg(test)]
mod tests;
