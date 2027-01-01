//! The domains of a crate and what each uses. A domain is a top-level module of a library; two of them that
//! lead to each other, directly or through others, cannot be read, tested or moved apart.
//! `cargo xtask deps-check` reads the links of the code map ([`crate::codemap`], tests left out) and judges
//! them by the order of each crate's domains ([`super::order`]).

use std::collections::BTreeSet;

use super::order;
use crate::Result;
use crate::codemap::{self, CodeMap, Module};

/// A crate, one of its domains and another that the first names.
pub(crate) type Link = (String, String, String);

pub fn run() -> Result<()> {
    let orders = order::read()?;
    let map = codemap::read()?;
    let problems = order::problems(&orders, &all(&map), &links(&map));
    if !problems.is_empty() {
        return Err(format!(
            "domains of a crate (crates/xtask/src/deps_check/domain_order.txt):\n  {}",
            problems.join("\n  ")
        ));
    }
    for (krate, order) in &orders {
        let (domains, up) = order.counts();
        println!("xtask: the {domains} domains of {krate} in order, but for {up} links that go up");
    }
    Ok(())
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

    #[test]
    fn a_domain_uses_what_its_submodules_use() {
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
        let link = |from: &str, to: &str| ("one".to_owned(), from.to_owned(), to.to_owned());
        assert_eq!(
            links(&map),
            BTreeSet::from([link("a", "b"), link("b", "a"), link("b", "c")])
        );
    }
}
