//! No new knot between the domains of a crate. A domain is a top-level module of a library; two of
//! them that name each other cannot be read, tested or moved apart.
//! `cargo xtask deps-check` reads the links of the code map ([`crate::codemap`], tests left out)
//! and refuses a pair of domains that name each other when `mutual_domains.txt` does not list it. A
//! pair no longer mutual must leave the list, so the list only shrinks unless someone writes a
//! reason in it. A crate whose domains have an order is judged by it instead ([`super::order`]).

use std::collections::BTreeSet;

use super::order;
use crate::Result;
use crate::codemap::{self, CodeMap, Module};

/// `<crate> <domain> <domain>` per line, the domains in order; `#` starts a comment.
const LISTED: &str = include_str!("mutual_domains.txt");

/// A crate and two of its domains, in order.
type Pair = (String, String, String);

/// A crate, one of its domains and another that the first names.
pub(crate) type Link = (String, String, String);

pub fn run() -> Result<()> {
    let listed = parse(LISTED)?;
    let orders = order::read()?;
    let map = codemap::read()?;
    let links = links(&map);
    let mut found = mutual(&links);
    found.retain(|(krate, ..)| !orders.contains_key(krate));
    let mut problems = Vec::new();
    for (file, told) in [
        ("mutual_domains.txt", compare(&listed, &found)),
        (
            "domain_order.txt",
            order::problems(&orders, &all(&map), &links),
        ),
    ] {
        if !told.is_empty() {
            let told = told.join("\n  ");
            problems.push(format!(
                "domains of a crate (crates/xtask/src/deps_check/{file}):\n  {told}"
            ));
        }
    }
    if !problems.is_empty() {
        return Err(problems.join("\n"));
    }
    println!(
        "xtask: no new pair of domains that name each other ({} known)",
        listed.len()
    );
    for (krate, order) in &orders {
        let (domains, up) = order.counts();
        println!("xtask: the {domains} domains of {krate} in order, but for {up} links that go up");
    }
    Ok(())
}

fn parse(text: &str) -> Result<BTreeSet<Pair>> {
    let mut pairs = BTreeSet::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default();
        let words: Vec<&str> = line.split_whitespace().collect();
        match words[..] {
            [] => {}
            [krate, a, b] if a < b => {
                pairs.insert((krate.to_owned(), a.to_owned(), b.to_owned()));
            }
            _ => {
                return Err(format!(
                    "mutual_domains.txt:{}: expected `<crate> <domain> <domain>`, the domains in \
                     order",
                    index + 1
                ));
            }
        }
    }
    Ok(pairs)
}

/// The domain of a module of a library: its crate, and the top-level module it is in.
pub(crate) fn domain(module: &Module) -> Option<(&str, &str)> {
    // A binary's own modules assemble the domains, and this tool's are commands: they are none.
    (module.target == module.krate && module.krate != "xtask").then_some(())?;
    Some((module.krate.as_str(), module.path.first()?.as_str()))
}

/// Every domain of the workspace's libraries.
fn all(map: &CodeMap) -> BTreeSet<(String, String)> {
    (map.modules.iter())
        .filter_map(domain)
        .map(|(krate, domain)| (krate.to_owned(), domain.to_owned()))
        .collect()
}

/// The links from a domain to another of the same crate.
pub(crate) fn links(map: &CodeMap) -> BTreeSet<Link> {
    let domain = |index: usize| domain(map.modules.get(index)?);
    map.edges
        .keys()
        .filter_map(|&(from, to)| {
            let ((from_crate, from), (to_crate, to)) = (domain(from)?, domain(to)?);
            (from_crate == to_crate && from != to)
                .then(|| (from_crate.to_owned(), from.to_owned(), to.to_owned()))
        })
        .collect()
}

/// The pairs of domains that name each other, in the workspace's libraries.
fn mutual(links: &BTreeSet<Link>) -> BTreeSet<Pair> {
    links
        .iter()
        .filter(|(krate, from, to)| {
            from < to && links.contains(&(krate.clone(), to.clone(), from.clone()))
        })
        .cloned()
        .collect()
}

fn compare(listed: &BTreeSet<Pair>, found: &BTreeSet<Pair>) -> Vec<String> {
    let new = found.difference(listed).map(|(krate, a, b)| {
        format!(
            "`{krate} {a} {b}`: these two now name each other. Pass what one needs as an argument, \
             or move it to the other; else list the pair with its reason"
        )
    });
    let gone = listed.difference(found).map(|(krate, a, b)| {
        format!("`{krate} {a} {b}`: no longer name each other, remove the line")
    });
    new.chain(gone).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(modules: &[(&str, &str, &[&str])], edges: &[(usize, usize)]) -> CodeMap {
        CodeMap {
            crates: Vec::new(),
            modules: modules
                .iter()
                .map(|&(krate, target, path)| Module {
                    krate: krate.to_owned(),
                    target: target.to_owned(),
                    path: path.iter().map(|&name| name.to_owned()).collect(),
                    file: String::new(),
                    summary: String::new(),
                    lines: 0,
                })
                .collect(),
            edges: edges.iter().map(|&edge| (edge, 1)).collect(),
        }
    }

    fn pair(krate: &str, a: &str, b: &str) -> Pair {
        (krate.to_owned(), a.to_owned(), b.to_owned())
    }

    #[test]
    fn two_domains_that_name_each_other_are_found_through_their_submodules() {
        let map = map(
            &[
                ("one", "one", &["b"]),
                ("one", "one", &["b", "inner"]),
                ("one", "one", &["a", "inner"]),
                ("one", "one", &["c"]),
                ("one", "one (bin)", &["a"]),
                ("one", "one", &[]),
                ("two", "two", &["b"]),
            ],
            // Inside `b`; `a` and `b` both ways; `c` one way; the binary, the root and another
            // crate both ways.
            &[
                (0, 1),
                (1, 0),
                (1, 2),
                (2, 0),
                (0, 3),
                (4, 3),
                (3, 4),
                (5, 3),
                (3, 5),
                (6, 3),
                (3, 6),
            ],
        );
        assert_eq!(
            mutual(&links(&map)),
            BTreeSet::from([pair("one", "a", "b")])
        );
    }

    #[test]
    fn a_new_pair_and_one_that_is_gone_are_both_told() {
        let listed = parse("# known\none a b # why\n\n").unwrap();
        assert!(compare(&listed, &listed).is_empty());
        let found = BTreeSet::from([pair("one", "a", "c")]);
        let told = compare(&listed, &found);
        assert_eq!(told.len(), 2, "{told:?}");
        assert!(told[0].contains("`one a c`: these two now"), "{told:?}");
        assert!(told[1].contains("`one a b`: no longer"), "{told:?}");
        assert!(parse("one b a").is_err());
        assert!(parse("one a").is_err());
    }
}
