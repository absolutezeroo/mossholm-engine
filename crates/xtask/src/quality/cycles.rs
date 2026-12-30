//! The domains of a crate that lead back to one another, directly or through others, against those that did
//! before. A domain is a top-level module of a library, and the links are those `deps-check` reads
//! ([`crate::deps_check::domains::links`]). That check judges two domains that name each other; a longer way
//! round is only told here.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::deps_check::domains::Link;

/// The domains of the crate `krate` that all lead to one another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub krate: String,
    pub members: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// None that was not in it before.
    Same,
    /// None of its members was in one.
    New,
    /// One that was there, with these added.
    Grew(BTreeSet<String>),
    /// These were apart.
    Joined(Vec<BTreeSet<String>>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cycle {
    pub group: Group,
    pub change: Change,
    /// Its links that were not there before.
    pub new_links: Vec<(String, String)>,
    /// The shortest way round through a new link, which comes first: `a b c a`. Empty for [`Change::Same`].
    pub way: Vec<String>,
    /// Domains of it that did not exist, when others of the crate are gone: they may be the same, renamed.
    pub maybe_renamed: Option<(BTreeSet<String>, BTreeSet<String>)>,
}

impl Cycle {
    /// Two domains that name each other: `deps-check` judges them.
    pub fn is_pair(&self) -> bool {
        self.group.members.len() == 2
    }
}

/// The domains of the libraries and the links between them, at one revision.
#[derive(Debug, Default, Clone)]
pub struct Domains {
    pub all: BTreeSet<(String, String)>,
    pub links: BTreeSet<Link>,
}

/// The groups of `after`, each with what became of it since `before`, then the groups of `before` whose members
/// no longer all lead to one another.
pub fn compare(before: &Domains, after: &Domains) -> (Vec<Cycle>, Vec<Group>) {
    let known = groups(&before.links);
    let now = groups(&after.links);
    let opened = (known.iter())
        .filter(|old| {
            !(now.iter()).any(|new| new.krate == old.krate && old.members.is_subset(&new.members))
        })
        .cloned()
        .collect();
    let cycles = (now.into_iter())
        .map(|group| judge(group, &known, before, after))
        .collect();
    (cycles, opened)
}

fn judge(group: Group, known: &[Group], before: &Domains, after: &Domains) -> Cycle {
    let held: Vec<&BTreeSet<String>> = (known.iter())
        .filter(|old| old.krate == group.krate && !old.members.is_disjoint(&group.members))
        .map(|old| &old.members)
        .collect();
    let change = match held[..] {
        [] => Change::New,
        [old] if group.members.is_subset(old) => Change::Same,
        [old] => Change::Grew(group.members.difference(old).cloned().collect()),
        _ => Change::Joined(held.iter().map(|&old| old.clone()).collect()),
    };
    let of_group = |links: &BTreeSet<Link>| -> BTreeSet<(String, String)> {
        (links.iter())
            .filter(|(krate, from, to)| {
                *krate == group.krate && group.members.contains(from) && group.members.contains(to)
            })
            .map(|(_, from, to)| (from.clone(), to.clone()))
            .collect()
    };
    let links = of_group(&after.links);
    let new_links: Vec<(String, String)> = links
        .difference(&of_group(&before.links))
        .cloned()
        .collect();
    // A link inside a group that was there closed nothing.
    let closes = |(from, to): &&(String, String)| {
        !(held.iter()).any(|old| old.contains(from) && old.contains(to))
    };
    let way = if change == Change::Same {
        Vec::new()
    } else {
        (new_links.iter().filter(closes))
            .filter_map(|(from, to)| way_round(&links, from, to))
            .min_by_key(Vec::len)
            .unwrap_or_default()
    };
    let named = |domains: &Domains| -> BTreeSet<String> {
        (domains.all.iter())
            .filter(|(krate, _)| *krate == group.krate)
            .map(|(_, domain)| domain.clone())
            .collect()
    };
    let (were, are) = (named(before), named(after));
    let unheard: BTreeSet<String> = group.members.difference(&were).cloned().collect();
    let gone: BTreeSet<String> = were.difference(&are).cloned().collect();
    let maybe_renamed = (!unheard.is_empty() && !gone.is_empty()).then_some((unheard, gone));
    Cycle {
        group,
        change,
        new_links,
        way,
        maybe_renamed,
    }
}

/// The groups of two domains and more, by crate then by first member.
fn groups(links: &BTreeSet<Link>) -> Vec<Group> {
    let mut crates: BTreeMap<&str, BTreeSet<(&str, &str)>> = BTreeMap::new();
    for (krate, from, to) in links {
        (crates.entry(krate.as_str()).or_default()).insert((from.as_str(), to.as_str()));
    }
    let mut found = Vec::new();
    for (krate, links) in crates {
        // A crate has a few dozen domains: where each leads is asked of each, plainly.
        let domains: BTreeSet<&str> = links.iter().flat_map(|&(from, to)| [from, to]).collect();
        let leads: BTreeMap<&str, BTreeSet<&str>> = (domains.iter())
            .map(|&from| (from, reached(&links, from)))
            .collect();
        let mut placed = BTreeSet::new();
        for &domain in &domains {
            let members: BTreeSet<&str> = (leads[domain].iter().copied())
                .filter(|other| leads[other].contains(domain))
                .collect();
            if members.len() > 1 && placed.insert(domain) {
                placed.extend(&members);
                found.push(Group {
                    krate: krate.to_owned(),
                    members: members.into_iter().map(str::to_owned).collect(),
                });
            }
        }
    }
    found
}

/// Every domain that `from` leads to: itself only when something leads back to it.
fn reached<'a>(links: &BTreeSet<(&'a str, &'a str)>, from: &str) -> BTreeSet<&'a str> {
    let mut seen = BTreeSet::new();
    let mut to_follow = vec![from];
    while let Some(at) = to_follow.pop() {
        for &(_, to) in links.iter().filter(|&&(from, _)| from == at) {
            if seen.insert(to) {
                to_follow.push(to);
            }
        }
    }
    seen
}

/// The shortest way from `from` through its link to `to` and back: `from`, `to`, ..., `from`.
fn way_round(links: &BTreeSet<(String, String)>, from: &str, to: &str) -> Option<Vec<String>> {
    // Each domain reached, by the one it was reached from.
    let mut came: BTreeMap<&str, &str> = BTreeMap::new();
    let mut to_follow = VecDeque::from([to]);
    while let Some(at) = to_follow.pop_front() {
        if at == from {
            let mut back = vec![from.to_owned()];
            let mut step = from;
            while step != to {
                step = *came.get(step)?;
                back.push(step.to_owned());
            }
            back.push(from.to_owned());
            back.reverse();
            return Some(back);
        }
        for (_, next) in links.iter().filter(|(from, _)| from == at) {
            if next != to && !came.contains_key(next.as_str()) {
                came.insert(next, at);
                to_follow.push_back(next);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The domains of the crate `one`, linked as `a>b c>d`.
    fn domains(links: &str) -> Domains {
        let mut domains = Domains::default();
        for link in links.split_whitespace() {
            let (from, to) = link.split_once('>').unwrap();
            for domain in [from, to] {
                domains.all.insert(("one".to_owned(), domain.to_owned()));
            }
            let link = ("one".to_owned(), from.to_owned(), to.to_owned());
            domains.links.insert(link);
        }
        domains
    }

    fn set(names: &str) -> BTreeSet<String> {
        names.split_whitespace().map(str::to_owned).collect()
    }

    fn told(before: &str, after: &str) -> (Vec<Cycle>, Vec<Group>) {
        compare(&domains(before), &domains(after))
    }

    #[test]
    fn a_way_round_without_a_mutual_pair_is_told_whole() {
        assert_eq!(told("", "a>b b>c"), (vec![], vec![]));
        let (cycles, _) = told("a>b b>c", "a>b b>c c>a");
        assert_eq!(cycles.len(), 1);
        assert_eq!(cycles[0].group.members, set("a b c"));
        assert_eq!(cycles[0].change, Change::New);
        assert_eq!(cycles[0].new_links, [("c".to_owned(), "a".to_owned())]);
        assert_eq!(cycles[0].way, ["c", "a", "b", "c"]);
        assert!(!cycles[0].is_pair());
        // The link taken away again.
        let (cycles, opened) = told("a>b b>c c>a", "a>b b>c");
        assert!(cycles.is_empty());
        assert_eq!(opened.len(), 1);
    }

    #[test]
    fn two_that_name_each_other_are_left_to_the_check_of_pairs() {
        let (cycles, _) = told("a>b", "a>b b>a");
        assert!(cycles[0].is_pair());
        assert_eq!(cycles[0].way, ["b", "a", "b"]);
    }

    /// It stays visible, and a new link inside it is no new cycle.
    #[test]
    fn a_group_that_was_there_is_the_same() {
        let (cycles, opened) = told("a>b b>c c>a", "a>b b>c c>a a>c");
        assert_eq!(cycles[0].change, Change::Same);
        assert_eq!(cycles[0].new_links, [("a".to_owned(), "c".to_owned())]);
        assert!(cycles[0].way.is_empty());
        assert!(opened.is_empty());
    }

    #[test]
    fn a_group_that_grows_and_two_that_join_are_told_apart() {
        let (cycles, _) = told("a>b b>a b>c", "a>b b>a b>c c>a");
        assert_eq!(cycles[0].change, Change::Grew(set("c")));
        assert_eq!(cycles[0].way.first().map(String::as_str), Some("c"));

        let (cycles, _) = told("a>b b>a c>d d>c a>c", "a>b b>a c>d d>c a>c d>b");
        assert_eq!(cycles.len(), 1);
        assert_eq!(
            cycles[0].change,
            Change::Joined(vec![set("a b"), set("c d")])
        );
        assert_eq!(cycles[0].way, ["d", "b", "a", "c", "d"]);
    }

    /// One domain gone and another come in the same crate may be one renamed: a person says.
    #[test]
    fn a_renamed_domain_is_in_doubt() {
        let (cycles, opened) = told("a>b b>c c>a", "a>b b>d d>a");
        assert_eq!(cycles[0].maybe_renamed, Some((set("d"), set("c"))));
        assert_eq!(opened.len(), 1);
        let (cycles, _) = told("a>b", "a>b b>d d>a");
        assert_eq!(cycles[0].maybe_renamed, None);
    }

    #[test]
    fn crates_are_not_mixed() {
        let mut after = domains("a>b");
        let link = ("two".to_owned(), "b".to_owned(), "a".to_owned());
        after.links.insert(link);
        assert_eq!(compare(&Domains::default(), &after), (vec![], vec![]));
    }
}
