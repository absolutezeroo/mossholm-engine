//! The workspace as a graph: its crates and their dependencies (from `cargo metadata`), the
//! module tree of each library and binary target (walked from the root file through its
//! `mod name;` declarations), and the module-to-module edges the sources name.
//!
//! A path is resolved to the module that defines what it names: `crate::a::b::Item` goes to
//! `a::b`, and a name re-exported with `pub use` is followed to where it comes from
//! (`game_voxel::BlockId` goes to `game_voxel::chunk::storage`). A `pub use` is an export, not
//! a use: it is followed, but adds no edge.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use super::source::{self, SourceFile};
use crate::Result;
use crate::deps_check::{DepKind, workspace_dependencies};
use crate::json::Json;

/// How many re-exports in a row a path may go through before resolution gives up (a cycle of
/// `pub use` would otherwise never end).
const MAX_REEXPORT_HOPS: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crate {
    pub name: String,
    pub summary: String,
    /// Workspace crates named as normal or build dependencies.
    pub deps: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Module {
    /// The package this module belongs to.
    pub krate: String,
    /// The package name, or `<package> (bin)` for the binary of a package that also has a
    /// library.
    pub target: String,
    /// The module path inside its target, empty for the root.
    pub path: Vec<String>,
    /// Relative to the workspace root, with `/`.
    pub file: String,
    pub summary: String,
    pub lines: usize,
}

impl Module {
    /// `target::a::b`, or `target` for a root.
    pub fn name(&self) -> String {
        if self.path.is_empty() {
            self.target.clone()
        } else {
            format!("{}::{}", self.target, self.path.join("::"))
        }
    }
}

#[derive(Debug, Default)]
pub struct CodeMap {
    /// In layering order: a crate comes after everything it depends on.
    pub crates: Vec<Crate>,
    /// Grouped by target, a parent before its children.
    pub modules: Vec<Module>,
    /// `(from, to) -> number of references`, indices into `modules`.
    pub edges: BTreeMap<(usize, usize), usize>,
}

impl CodeMap {
    pub fn uses(&self, module: usize) -> impl Iterator<Item = usize> + '_ {
        self.edges
            .keys()
            .filter(move |(from, _)| *from == module)
            .map(|&(_, to)| to)
    }

    pub fn used_by(&self, module: usize) -> impl Iterator<Item = usize> + '_ {
        self.edges
            .keys()
            .filter(move |(_, to)| *to == module)
            .map(|&(from, _)| from)
    }
}

/// A library or binary target of a workspace package.
struct Target {
    krate: String,
    label: String,
    root: PathBuf,
    lib: bool,
}

/// A module found while walking a target, with its parsed source.
struct Found {
    target: usize,
    path: Vec<String>,
    file: PathBuf,
    source: SourceFile,
    lines: usize,
}

/// Builds the map from `cargo metadata --no-deps` output; files are read from disk.
pub fn build(metadata: &Json, root: &Path) -> Result<CodeMap> {
    let (members, dependencies) = workspace_dependencies(metadata)?;
    let targets = targets(metadata)?;
    let mut found = Vec::new();
    for index in 0..targets.len() {
        walk(&targets, index, &mut found)?;
    }
    let index: BTreeMap<(usize, Vec<String>), usize> = found
        .iter()
        .enumerate()
        .map(|(i, f)| ((f.target, f.path.clone()), i))
        .collect();
    // Package names as they appear in paths (`-` is `_` there), to their library target.
    let libraries: BTreeMap<String, usize> = targets
        .iter()
        .enumerate()
        .filter(|(_, t)| t.lib)
        .map(|(i, t)| (t.krate.replace('-', "_"), i))
        .collect();
    let resolver = Resolver {
        found: &found,
        index: &index,
        libraries: &libraries,
    };
    let mut edges = BTreeMap::new();
    for (from, module) in found.iter().enumerate() {
        let used = module
            .source
            .uses
            .iter()
            .filter(|leaf| !leaf.public)
            .map(|leaf| &leaf.path)
            .chain(&module.source.paths);
        for path in used {
            let Some((target, absolute)) = resolver.absolute(from, path) else {
                continue;
            };
            let to = resolver.resolve(target, &absolute, 0);
            if to != from {
                *edges.entry((from, to)).or_insert(0) += 1;
            }
        }
    }

    let modules = found
        .iter()
        .map(|f| {
            let target = &targets[f.target];
            Module {
                krate: target.krate.clone(),
                target: target.label.clone(),
                path: f.path.clone(),
                file: relative(root, &f.file),
                summary: f.source.summary.clone(),
                lines: f.lines,
            }
        })
        .collect::<Vec<_>>();
    let mut crates = Vec::new();
    for name in &members {
        // The library's doc describes the crate; a binary-only crate has its binary's.
        let summary = modules
            .iter()
            .filter(|m| &m.krate == name && m.path.is_empty())
            .min_by_key(|m| m.target != *name)
            .map(|m| m.summary.clone())
            .unwrap_or_default();
        let deps: BTreeSet<String> = dependencies
            .iter()
            .filter(|d| &d.from == name && d.to != *name && d.kind != DepKind::Dev)
            .map(|d| d.to.clone())
            .collect();
        crates.push(Crate {
            name: name.clone(),
            summary,
            deps: deps.into_iter().collect(),
        });
    }
    sort_by_layer(&mut crates);
    // Modules follow their crate's order, the library before a binary.
    let order: BTreeMap<&str, usize> = crates
        .iter()
        .enumerate()
        .map(|(i, c)| (c.name.as_str(), i))
        .collect();
    let mut permutation: Vec<usize> = (0..modules.len()).collect();
    permutation.sort_by(|&a, &b| {
        let key = |m: &Module| (order.get(m.krate.as_str()).copied(), m.target.clone());
        key(&modules[a])
            .cmp(&key(&modules[b]))
            .then_with(|| modules[a].path.cmp(&modules[b].path))
    });
    let mut new_index = vec![0; modules.len()];
    for (new, &old) in permutation.iter().enumerate() {
        new_index[old] = new;
    }
    let modules = permutation.iter().map(|&i| modules[i].clone()).collect();
    let edges = edges
        .into_iter()
        .map(|((from, to), count)| ((new_index[from], new_index[to]), count))
        .collect();
    Ok(CodeMap {
        crates,
        modules,
        edges,
    })
}

/// Sorts crates so that each comes after its dependencies: by depth (the longest dependency
/// chain below it), then by name.
fn sort_by_layer(crates: &mut [Crate]) {
    let deps: BTreeMap<String, Vec<String>> = crates
        .iter()
        .map(|c| (c.name.clone(), c.deps.clone()))
        .collect();
    fn depth(name: &str, deps: &BTreeMap<String, Vec<String>>, seen: usize) -> usize {
        // Deeper than the crate count means a cycle, which cargo forbids anyway.
        if seen > deps.len() {
            return 0;
        }
        deps.get(name)
            .map(|d| {
                d.iter()
                    .map(|n| depth(n, deps, seen + 1) + 1)
                    .max()
                    .unwrap_or(0)
            })
            .unwrap_or(0)
    }
    crates.sort_by_key(|c| (depth(&c.name, &deps, 0), c.name.clone()));
}

/// The library and binary targets of the workspace members.
fn targets(metadata: &Json) -> Result<Vec<Target>> {
    let packages = metadata
        .get("packages")
        .and_then(Json::as_array)
        .ok_or("cargo metadata: no `packages` array")?;
    let mut out = Vec::new();
    for package in packages {
        let krate = package
            .get("name")
            .and_then(Json::as_str)
            .ok_or("cargo metadata: a package has no name")?;
        let declared = package
            .get("targets")
            .and_then(Json::as_array)
            .ok_or_else(|| format!("cargo metadata: {krate} has no `targets` array"))?;
        let mut libs = Vec::new();
        let mut bins = Vec::new();
        for target in declared {
            let kinds: Vec<&str> = target
                .get("kind")
                .and_then(Json::as_array)
                .unwrap_or_default()
                .iter()
                .filter_map(Json::as_str)
                .collect();
            let Some(root) = target.get("src_path").and_then(Json::as_str) else {
                return Err(format!(
                    "cargo metadata: a target of {krate} has no src_path"
                ));
            };
            if kinds
                .iter()
                .any(|k| matches!(*k, "lib" | "rlib" | "proc-macro"))
            {
                libs.push(PathBuf::from(root));
            } else if kinds.contains(&"bin") {
                bins.push(PathBuf::from(root));
            }
        }
        let has_lib = !libs.is_empty();
        for root in libs {
            out.push(Target {
                krate: krate.to_owned(),
                label: krate.to_owned(),
                root,
                lib: true,
            });
        }
        let several_bins = bins.len() > 1;
        for root in bins {
            let label = match (has_lib, several_bins) {
                (false, false) => krate.to_owned(),
                (true, false) => format!("{krate} (bin)"),
                (_, true) => {
                    let stem = root
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    format!("{krate} (bin {stem})")
                }
            };
            out.push(Target {
                krate: krate.to_owned(),
                label,
                root,
                lib: false,
            });
        }
    }
    Ok(out)
}

/// Every module of `targets[target]`, from its root file down its `mod name;` declarations.
fn walk(targets: &[Target], target: usize, found: &mut Vec<Found>) -> Result<()> {
    let root = &targets[target].root;
    let mut stack = vec![(Vec::new(), root.clone())];
    while let Some((path, file)) = stack.pop() {
        let text =
            fs::read_to_string(&file).map_err(|e| format!("reading {}: {e}", file.display()))?;
        let source = source::parse(&text);
        // `lib.rs`/`main.rs`/`mod.rs` declare children beside them, `a.rs` in `a/`.
        let is_root = &file == root || file.file_stem().is_some_and(|s| s == "mod");
        let dir = match (file.parent(), file.file_stem()) {
            (Some(parent), _) if is_root => parent.to_path_buf(),
            (Some(parent), Some(stem)) => parent.join(stem),
            _ => PathBuf::new(),
        };
        for child in source.children.iter().rev() {
            let flat = dir.join(format!("{child}.rs"));
            let nested = dir.join(child).join("mod.rs");
            let child_file = if flat.is_file() {
                flat
            } else if nested.is_file() {
                nested
            } else {
                eprintln!(
                    "xtask: codemap: `mod {child};` in {} has no file, skipped",
                    file.display()
                );
                continue;
            };
            let mut child_path = path.clone();
            child_path.push(child.clone());
            stack.push((child_path, child_file));
        }
        found.push(Found {
            target,
            path,
            file,
            lines: text.lines().count(),
            source,
        });
    }
    Ok(())
}

struct Resolver<'a> {
    found: &'a [Found],
    index: &'a BTreeMap<(usize, Vec<String>), usize>,
    libraries: &'a BTreeMap<String, usize>,
}

impl Resolver<'_> {
    fn module(&self, target: usize, path: &[String]) -> Option<usize> {
        self.index.get(&(target, path.to_vec())).copied()
    }

    /// `path`, written in module `from`, as `(target, path from that target's root)`; `None`
    /// for a path outside the workspace (`std::…`, an external crate, a local item).
    fn absolute(&self, from: usize, path: &[String]) -> Option<(usize, Vec<String>)> {
        self.absolute_hops(from, path, 0)
    }

    fn absolute_hops(
        &self,
        from: usize,
        path: &[String],
        hops: usize,
    ) -> Option<(usize, Vec<String>)> {
        let module = &self.found[from];
        let (first, rest) = path.split_first()?;
        let joined = |base: &[String], rest: &[String]| -> Vec<String> {
            base.iter().chain(rest).cloned().collect()
        };
        match first.as_str() {
            "crate" => Some((module.target, rest.to_vec())),
            "self" => Some((module.target, joined(&module.path, rest))),
            "super" => {
                let ups = path.iter().take_while(|s| *s == "super").count();
                let keep = module.path.len().checked_sub(ups)?;
                Some((module.target, joined(&module.path[..keep], &path[ups..])))
            }
            _ => {
                let mut child = module.path.clone();
                child.push(first.clone());
                if self.module(module.target, &child).is_some() {
                    return Some((module.target, joined(&module.path, path)));
                }
                // A name the module imported (`use crate::b;` then `b::g()`): the import's path
                // stands for it. `use low;` would lead back to `low` itself: not followed.
                let import = module
                    .source
                    .uses
                    .iter()
                    .find(|leaf| leaf.name() == Some(first.as_str()) && leaf.path.len() > 1);
                if let Some(leaf) = import {
                    let mut expanded = leaf.path.clone();
                    expanded.extend_from_slice(rest);
                    // An import may name another import (`use a::b; use b::c;`): bounded.
                    return match expanded.first() {
                        Some(head) if head == first || hops >= MAX_REEXPORT_HOPS => None,
                        _ => self.absolute_hops(from, &expanded, hops + 1),
                    };
                }
                let &target = self.libraries.get(first)?;
                Some((target, rest.to_vec()))
            }
        }
    }

    /// The module defining what `path` names, in `target`: the deepest module on the path,
    /// re-exports followed.
    fn resolve(&self, target: usize, path: &[String], hops: usize) -> usize {
        let mut current: Vec<String> = Vec::new();
        let mut module = self.module(target, &current).unwrap_or_default();
        for segment in path {
            current.push(segment.clone());
            if let Some(child) = self.module(target, &current) {
                module = child;
                continue;
            }
            if hops < MAX_REEXPORT_HOPS {
                let reexport = self.found[module]
                    .source
                    .uses
                    .iter()
                    .find(|leaf| leaf.public && leaf.name() == Some(segment.as_str()));
                if let Some(leaf) = reexport
                    && let Some((next_target, absolute)) = self.absolute(module, &leaf.path)
                {
                    return self.resolve(next_target, &absolute, hops + 1);
                }
            }
            break;
        }
        module
    }
}

fn relative(root: &Path, file: &Path) -> String {
    file.strip_prefix(root)
        .unwrap_or(file)
        .to_string_lossy()
        .replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A two-crate workspace on disk: `low` (a library re-exporting `Thing` from
    /// `deep::inner`) and `high` (a library and a binary using it).
    fn workspace(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("xtask-codemap-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let files = [
            (
                "low/src/lib.rs",
                "//! The low crate. More.\nmod deep;\npub use deep::inner::Thing;\n",
            ),
            ("low/src/deep.rs", "//! Deep.\npub mod inner;\n"),
            (
                "low/src/deep/inner.rs",
                "//! Inner.\npub struct Thing;\nfn f() { super::super::helper(); }\n",
            ),
            (
                "high/src/lib.rs",
                "//! The high crate.\nmod a;\nmod b;\n#[cfg(test)]\nmod tests;\n",
            ),
            (
                "high/src/a.rs",
                "//! A.\nuse low::Thing;\nuse crate::b::{self, B};\nfn f() { b::g(); }\n\
                 #[cfg(test)]\nmod tests { use low::deep::Hidden; }\n",
            ),
            ("high/src/b.rs", "//! B.\npub struct B;\npub fn g() {}\n"),
            ("high/src/tests.rs", "use crate::a;\n"),
            (
                "high/src/main.rs",
                "//! High's binary.\nfn main() { high::a::f(); }\n",
            ),
        ];
        for (path, text) in files {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        root
    }

    fn metadata(root: &Path) -> Json {
        let src = |p: &str| root.join(p).to_string_lossy().replace('\\', "/");
        Json::parse(&format!(
            r#"{{"packages": [
                {{"name": "low", "dependencies": [],
                  "targets": [{{"kind": ["lib"], "src_path": "{}"}}]}},
                {{"name": "high", "dependencies": [{{"name": "low", "kind": null}}],
                  "targets": [{{"kind": ["lib"], "src_path": "{}"}},
                              {{"kind": ["bin"], "src_path": "{}"}},
                              {{"kind": ["test"], "src_path": "{}"}}]}}
            ]}}"#,
            src("low/src/lib.rs"),
            src("high/src/lib.rs"),
            src("high/src/main.rs"),
            src("high/tests/t.rs"),
        ))
        .unwrap()
    }

    #[test]
    fn modules_and_resolved_edges() {
        let root = workspace("edges");
        let map = build(&metadata(&root), &root).unwrap();
        let _ = fs::remove_dir_all(&root);

        let names: Vec<String> = map.modules.iter().map(Module::name).collect();
        // Layering order, then targets, parents before children; test modules left out.
        assert_eq!(
            names,
            [
                "low",
                "low::deep",
                "low::deep::inner",
                "high",
                "high::a",
                "high::b",
                "high (bin)"
            ]
        );
        assert_eq!(map.crates[0].name, "low");
        assert_eq!(map.crates[0].summary, "The low crate.");
        assert_eq!(map.crates[1].deps, ["low"]);
        assert_eq!(map.modules[6].file, "high/src/main.rs");

        let edges: Vec<(String, String)> = map
            .edges
            .keys()
            .map(|&(from, to)| (names[from].clone(), names[to].clone()))
            .collect();
        let edge = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(
            edges,
            [
                // `super::super::helper()`: the crate root. The root's `pub use` adds no edge.
                edge("low::deep::inner", "low"),
                // `low::Thing` follows the re-export to where `Thing` is defined; `crate::b`
                // and the inline `b::g()` are one edge. The test module's `use` is ignored.
                edge("high::a", "low::deep::inner"),
                edge("high::a", "high::b"),
                // The binary uses its own library.
                edge("high (bin)", "high::a"),
            ]
        );
        assert_eq!(map.edges.values().copied().max(), Some(3));
    }
}
