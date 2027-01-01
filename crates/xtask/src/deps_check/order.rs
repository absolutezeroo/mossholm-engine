//! The order of a crate's domains, from the lowest to the highest: a domain names only those below it. Two
//! that name each other are the shortest way round; an order refuses the longer ones too, since a way round
//! has at least one link that goes up.
//! `domain_order.txt` holds the order of each crate whose domains use one another, and the links that still go
//! up, with why. `cargo xtask deps-check` refuses a crate without its order, a link that goes up without being
//! there, and a line that no longer says what is: the list only shrinks unless someone writes a reason in it.

use std::collections::{BTreeMap, BTreeSet};

use super::domains::Link;
use crate::Result;

const ORDERED: &str = include_str!("domain_order.txt");

/// What `domain_order.txt` says of one crate.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Order {
    /// Its domains, from the lowest to the highest.
    domains: Vec<String>,
    /// The links from a domain to one above it that are still there.
    up: BTreeSet<(String, String)>,
}

/// The order of each crate, by its name.
pub(super) type Orders = BTreeMap<String, Order>;

pub(super) fn read() -> Result<Orders> {
    parse(ORDERED)
}

/// `crate <name>`, then its `domain <name>` from the lowest to the highest, then `up <from> <to> # why`.
fn parse(text: &str) -> Result<Orders> {
    let mut orders = Orders::new();
    let mut current: Option<String> = None;
    for (index, line) in text.lines().enumerate() {
        let wrong = |what: &str| format!("domain_order.txt:{}: {what}", index + 1);
        let (line, why) = line.split_once('#').unwrap_or((line, ""));
        let words: Vec<&str> = line.split_whitespace().collect();
        if let ["crate", krate] = words[..] {
            if orders.insert(krate.to_owned(), Order::default()).is_some() {
                return Err(wrong("this crate has an order already"));
            }
            current = Some(krate.to_owned());
            continue;
        }
        if words.is_empty() {
            continue;
        }
        let order = (current.as_ref())
            .and_then(|krate| orders.get_mut(krate))
            .ok_or_else(|| wrong("no `crate <name>` before this line"))?;
        match words[..] {
            ["domain", name] => {
                if order.rank(name).is_some() {
                    return Err(wrong("this domain has its place already"));
                }
                order.domains.push(name.to_owned());
            }
            ["up", from, to] => {
                if why.trim().is_empty() {
                    return Err(wrong("a link that goes up needs its reason after a `#`"));
                }
                if !order.goes_up(from, to) {
                    return Err(wrong("this link does not go up in the order above"));
                }
                if !order.up.insert((from.to_owned(), to.to_owned())) {
                    return Err(wrong("this link is listed already"));
                }
            }
            _ => {
                return Err(wrong(
                    "expected `crate <name>`, `domain <name>` or `up <from> <to> # why`",
                ));
            }
        }
    }
    Ok(orders)
}

impl Order {
    fn rank(&self, domain: &str) -> Option<usize> {
        self.domains.iter().position(|name| name == domain)
    }

    /// Whether `to` is above `from`; no for a domain without a place, which is told by itself.
    fn goes_up(&self, from: &str, to: &str) -> bool {
        let (from, to) = (self.rank(from), self.rank(to));
        from.zip(to).is_some_and(|(from, to)| from < to)
    }

    /// How many domains it places, and how many links still go up.
    pub(super) fn counts(&self) -> (usize, usize) {
        (self.domains.len(), self.up.len())
    }
}

/// What is wrong with `orders`, for the domains `all` (a crate and one of its domains) and their `links`.
pub(super) fn problems(
    orders: &Orders,
    all: &BTreeSet<(String, String)>,
    links: &BTreeSet<Link>,
) -> Vec<String> {
    let linked: BTreeSet<&String> = links.iter().map(|(krate, ..)| krate).collect();
    let mut problems: Vec<String> = (linked.into_iter())
        .filter(|krate| !orders.contains_key(*krate))
        .map(|krate| {
            format!(
                "`{krate}`: its domains use one another and have no order. Write `crate {krate}`, then \
                 `domain <name>` for each, those it uses before it"
            )
        })
        .collect();
    for (krate, order) in orders {
        let there: BTreeSet<&str> = (all.iter())
            .filter(|(of, _)| of == krate)
            .map(|(_, domain)| domain.as_str())
            .collect();
        for domain in &there {
            if order.rank(domain).is_none() {
                problems.push(format!(
                    "`{krate} {domain}`: a domain without a place in the order. Put it above all it \
                     uses, and below what uses it"
                ));
            }
        }
        for domain in &order.domains {
            if !there.contains(domain.as_str()) {
                problems.push(format!(
                    "`{krate} {domain}`: no such domain, remove the line"
                ));
            }
        }
        let up: BTreeSet<(String, String)> = (links.iter())
            .filter(|(of, from, to)| of == krate && order.goes_up(from, to))
            .map(|(_, from, to)| (from.clone(), to.clone()))
            .collect();
        for (from, to) in up.difference(&order.up) {
            problems.push(format!(
                "`{krate} {from} {to}`: `{from}` now uses `{to}`, which is above it. Pass what it needs \
                 as an argument, or move it down; else list the link with its reason"
            ));
        }
        for (from, to) in order.up.difference(&up) {
            problems.push(format!(
                "`{krate} {from} {to}`: this link is gone, remove the line"
            ));
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The domains of the crate `one` and their links, written `a>b c>d`.
    fn code(links: &str) -> (BTreeSet<(String, String)>, BTreeSet<Link>) {
        let links: BTreeSet<Link> = (links.split_whitespace())
            .map(|link| link.split_once('>').unwrap())
            .map(|(from, to)| ("one".to_owned(), from.to_owned(), to.to_owned()))
            .collect();
        let all = (links.iter())
            .flat_map(|(krate, from, to)| [(krate, from), (krate, to)])
            .map(|(krate, domain)| (krate.clone(), domain.clone()))
            .collect();
        (all, links)
    }

    fn told(order: &str, links: &str) -> Vec<String> {
        let (all, links) = code(links);
        problems(&parse(order).unwrap(), &all, &links)
    }

    const ORDER: &str = "crate one\ndomain a\ndomain b\ndomain c\n";

    #[test]
    fn a_link_that_goes_down_is_free() {
        assert_eq!(told(ORDER, "c>b b>a c>a"), Vec::<String>::new());
    }

    #[test]
    fn a_new_link_that_goes_up_is_refused_until_it_is_listed() {
        let told_of_it = told(ORDER, "c>b b>a a>b");
        assert_eq!(told_of_it.len(), 1, "{told_of_it:?}");
        assert!(
            told_of_it[0].starts_with("`one a b`: `a` now uses `b`"),
            "{told_of_it:?}"
        );
        let listed = format!("{ORDER}up a b # why\n");
        assert_eq!(told(&listed, "c>b b>a a>b"), Vec::<String>::new());
    }

    #[test]
    fn a_link_that_is_gone_leaves_the_list() {
        let listed = format!("{ORDER}up a b # why\n");
        let told_of_it = told(&listed, "c>b b>a");
        assert_eq!(
            told_of_it,
            ["`one a b`: this link is gone, remove the line"]
        );
    }

    /// No two of them name each other, so nothing but the order sees it, whichever it is.
    #[test]
    fn a_way_round_through_a_third_is_refused_in_every_order() {
        for order in ["a b c", "a c b", "b a c", "b c a", "c a b", "c b a"] {
            let lines: String = (order.split(' '))
                .map(|domain| format!("domain {domain}\n"))
                .collect();
            let told_of_it = told(&format!("crate one\n{lines}"), "a>b b>c c>a");
            assert!(!told_of_it.is_empty(), "{order}");
            assert!(
                told_of_it.iter().all(|told| told.contains("now uses")),
                "{told_of_it:?}"
            );
        }
        // Without the link that closes it, the order of the three is fine.
        assert_eq!(
            told("crate one\ndomain c\ndomain b\ndomain a\n", "a>b b>c"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn every_domain_has_its_place_and_no_place_is_empty() {
        let told_of_it = told(ORDER, "c>a d>a");
        assert_eq!(told_of_it.len(), 2, "{told_of_it:?}");
        assert!(told_of_it[0].starts_with("`one d`: a domain without a place"));
        assert_eq!(told_of_it[1], "`one b`: no such domain, remove the line");
    }

    #[test]
    fn a_crate_whose_domains_use_one_another_has_its_order() {
        let none = parse("").unwrap();
        let (all, links) = code("a>b");
        let told_of_it = problems(&none, &all, &links);
        assert_eq!(told_of_it.len(), 1, "{told_of_it:?}");
        assert!(told_of_it[0].starts_with("`one`: its domains use one another"));
        // Those of another say nothing of it, and domains apart need none.
        assert_eq!(
            problems(&none, &all, &BTreeSet::new()),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_line_that_says_nothing_is_an_error() {
        for (text, what) in [
            ("domain a", "no `crate"),
            ("crate one\ncrate one", "an order already"),
            ("crate one\ndomain a\ndomain a", "its place already"),
            ("crate one\ndomain a\ndomain b\nup a b", "needs its reason"),
            (
                "crate one\ndomain a\ndomain b\nup a b #  ",
                "needs its reason",
            ),
            (
                "crate one\ndomain a\ndomain b\nup b a # why",
                "does not go up",
            ),
            ("crate one\ndomain a\nup a x # why", "does not go up"),
            (
                "crate one\ndomain a\ndomain b\nup a b # x\nup a b # y",
                "listed already",
            ),
            ("crate one\ndomain a b", "expected"),
        ] {
            let error = parse(text).unwrap_err();
            assert!(error.contains(what), "{text:?}: {error}");
        }
    }

    #[test]
    fn the_order_of_the_workspace_is_read() {
        read().unwrap();
    }
}
