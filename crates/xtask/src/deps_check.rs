//! `cargo xtask deps-check`: the layering rules between crates, read from `cargo metadata` and
//! `cargo tree` and judged against the tables of `main.rs`; then the links between the domains
//! inside each crate ([`domains`]).

pub(crate) mod domains;
mod order;

use std::collections::BTreeSet;
use std::fs;

use crate::json::Json;
use crate::{
    ALLOWED_DEPS, DEV_DEP_EXCEPTIONS, FORBIDDEN_DEPS, Result, TEST_ONLY_FEATURES, output,
    workspace_root,
};

pub(super) fn deps_check() -> Result<()> {
    // `--no-deps`: the workspace members only, with the dependencies they declare.
    let metadata = output("cargo", &["metadata", "--format-version", "1", "--no-deps"])?;
    let metadata = Json::parse(&metadata).map_err(|e| format!("cargo metadata: {e}"))?;
    let (members, dependencies) = workspace_dependencies(&metadata)?;
    let mut violations =
        layering_violations(&members, &dependencies, ALLOWED_DEPS, DEV_DEP_EXCEPTIONS);
    violations.extend(test_only_feature_violations(&metadata, TEST_ONLY_FEATURES)?);
    for member in &members {
        let file = format!("crates/{member}/Cargo.toml");
        let manifest = fs::read_to_string(workspace_root().join(&file))
            .map_err(|e| format!("reading {file}: {e}"))?;
        violations.extend(own_version_violations(&file, &manifest));
    }
    for (krate, forbidden) in FORBIDDEN_DEPS {
        let tree = output(
            "cargo",
            &[
                "tree",
                "--package",
                krate,
                "--edges",
                "normal",
                "--prefix",
                "none",
                "--format",
                "{p}",
            ],
        )?;
        let names: BTreeSet<&str> = tree
            .lines()
            .filter_map(|line| line.split_whitespace().next())
            .collect();
        for bad in *forbidden {
            if names.contains(bad) {
                violations.push(format!("{krate} (transitively) depends on {bad}"));
            }
        }
    }
    if violations.is_empty() {
        println!("xtask: dependency rules OK");
        domains::run()
    } else {
        Err(format!(
            "dependency rules violated (see the workspace map of AGENTS.md and \
             ARCHITECTURE.md):\n  {}",
            violations.join("\n  ")
        ))
    }
}

/// The dependencies of a member's manifest that are not inherited from `[workspace.dependencies]`
/// (INV-14): two members could each have their own version of a crate. A crate may name itself
/// (`path = "."`: its own test-only features).
fn own_version_violations(file: &str, manifest: &str) -> Vec<String> {
    let mut violations = Vec::new();
    let mut in_dependencies = false;
    for line in manifest.lines() {
        if let Some(section) = line.strip_prefix('[') {
            let section = section.split(']').next().unwrap_or_default();
            in_dependencies = section.ends_with("dependencies");
            if section.contains("dependencies.") {
                violations.push(format!(
                    "{file}: `[{section}]`: write it in the table, with `workspace = true`"
                ));
            }
            continue;
        }
        // A dependency starts its line; the rest of a long one is indented, or closes a list.
        let starts = |c: char| c.is_ascii_alphanumeric() || c == '"';
        if !in_dependencies || !line.starts_with(starts) {
            continue;
        }
        let compact: String = line.split_whitespace().collect();
        if !compact.contains("workspace=true") && !compact.contains("path=\".\"") {
            violations.push(format!(
                "{file}: `{}` is not inherited from `[workspace.dependencies]` (INV-14)",
                line.trim_end()
            ));
        }
    }
    violations
}

/// How a dependency is declared: `[dependencies]`, `[build-dependencies]` or
/// `[dev-dependencies]` (target-specific tables included).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DepKind {
    Normal,
    Build,
    Dev,
}

impl DepKind {
    const fn label(self) -> &'static str {
        match self {
            Self::Normal => "dependency",
            Self::Build => "build-dependency",
            Self::Dev => "dev-dependency",
        }
    }
}

/// A dependency a workspace member declares on another member.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct WorkspaceDep {
    pub(super) from: String,
    pub(super) to: String,
    pub(super) kind: DepKind,
}

/// The workspace members and their dependencies on each other, in `cargo metadata --no-deps`
/// order (its `packages` are exactly the members). A dependency's `name` is the package's,
/// even when the dependency is renamed; dependencies on other crates are left out.
pub(super) fn workspace_dependencies(metadata: &Json) -> Result<(Vec<String>, Vec<WorkspaceDep>)> {
    let packages = metadata
        .get("packages")
        .and_then(Json::as_array)
        .ok_or("cargo metadata: no `packages` array")?;
    let mut members = Vec::with_capacity(packages.len());
    for package in packages {
        let name = package
            .get("name")
            .and_then(Json::as_str)
            .ok_or("cargo metadata: a package has no name")?;
        members.push(name.to_owned());
    }
    let mut dependencies = Vec::new();
    for (package, from) in packages.iter().zip(&members) {
        let declared = package
            .get("dependencies")
            .and_then(Json::as_array)
            .ok_or_else(|| format!("cargo metadata: {from} has no `dependencies` array"))?;
        for dependency in declared {
            let to = dependency
                .get("name")
                .and_then(Json::as_str)
                .ok_or_else(|| format!("cargo metadata: a dependency of {from} has no name"))?;
            if !members.iter().any(|member| member == to) {
                continue;
            }
            // `null` for a normal dependency.
            let kind = match dependency.get("kind") {
                None | Some(Json::Null) => DepKind::Normal,
                Some(kind) => match kind.as_str() {
                    Some("build") => DepKind::Build,
                    Some("dev") => DepKind::Dev,
                    _ => {
                        return Err(format!(
                            "cargo metadata: unknown dependency kind {kind:?} ({from} -> {to})"
                        ));
                    }
                },
            };
            dependencies.push(WorkspaceDep {
                from: from.clone(),
                to: to.to_owned(),
                kind,
            });
        }
    }
    Ok((members, dependencies))
}

/// Every way a workspace member turns on one of `features` outside tests, in `cargo metadata
/// --no-deps` output: a normal or build dependency on the crate listing the feature, a
/// member's feature naming `crate/feature` (or `crate?/feature`), the crate's own `default`.
fn test_only_feature_violations(
    metadata: &Json,
    features: &[(&str, &str, &str)],
) -> Result<Vec<String>> {
    let packages = metadata
        .get("packages")
        .and_then(Json::as_array)
        .ok_or("cargo metadata: no `packages` array")?;
    let mut violations = Vec::new();
    for package in packages {
        let from = package
            .get("name")
            .and_then(Json::as_str)
            .ok_or("cargo metadata: a package has no name")?;
        let own_features = package
            .get("features")
            .and_then(Json::as_object)
            .unwrap_or(&[]);
        for &(krate, feature, why) in features {
            let named = [format!("{krate}/{feature}"), format!("{krate}?/{feature}")];
            for (own, enables) in own_features {
                let enables = enables.as_array().unwrap_or(&[]);
                let turns_on = enables.iter().filter_map(Json::as_str).any(|item| {
                    named.iter().any(|name| name == item)
                        || (from == krate && own == "default" && item == feature)
                });
                if turns_on {
                    violations.push(format!(
                        "{from}'s feature `{own}` turns on {krate}/{feature}, which {why}"
                    ));
                }
            }
            let declared = package
                .get("dependencies")
                .and_then(Json::as_array)
                .unwrap_or(&[]);
            for dependency in declared {
                if dependency.get("name").and_then(Json::as_str) != Some(krate) {
                    continue;
                }
                if dependency.get("kind").and_then(Json::as_str) == Some("dev") {
                    continue;
                }
                let enabled = dependency
                    .get("features")
                    .and_then(Json::as_array)
                    .unwrap_or(&[])
                    .iter()
                    .any(|item| item.as_str() == Some(feature));
                if enabled {
                    violations.push(format!(
                        "{from} depends on {krate} with `{feature}`, which {why}"
                    ));
                }
            }
        }
    }
    Ok(violations)
}

/// A layering table: `(crate, workspace crates it may depend on)`.
type Allowlist = [(&'static str, &'static [&'static str])];

/// The row of `krate` in an allowlist, empty if it has none.
fn allowed_for(krate: &str, allowed: &Allowlist) -> &'static [&'static str] {
    match allowed.iter().find(|&&(name, _)| name == krate) {
        Some(&(_, deps)) => deps,
        None => &[],
    }
}

/// Every crate reachable from `krate` through the allowlist, `krate` excluded unless a cycle
/// leads back to it.
fn reachable(krate: &str, allowed: &Allowlist) -> BTreeSet<&'static str> {
    let mut seen = BTreeSet::new();
    let mut stack = allowed_for(krate, allowed).to_vec();
    while let Some(next) = stack.pop() {
        if seen.insert(next) {
            stack.extend_from_slice(allowed_for(next, allowed));
        }
    }
    seen
}

/// The layering rule ([`ALLOWED_DEPS`]): every member has a row, its normal and build
/// dependencies on other members are in that row, and its dev-dependencies are reachable
/// through the rows, are the crate itself, or are listed in `dev_exceptions`.
fn layering_violations(
    members: &[String],
    dependencies: &[WorkspaceDep],
    allowed: &Allowlist,
    dev_exceptions: &[(&str, &str, &str)],
) -> Vec<String> {
    let mut violations = Vec::new();
    for member in members {
        if !allowed.iter().any(|&(name, _)| name == member.as_str()) {
            violations.push(format!(
                "{member} has no row in ALLOWED_DEPS (crates/xtask/src/main.rs): place it in \
                 the workspace map of AGENTS.md first"
            ));
        }
    }
    for WorkspaceDep { from, to, kind } in dependencies {
        let (from, to) = (from.as_str(), to.as_str());
        let ok = match kind {
            DepKind::Normal | DepKind::Build => allowed_for(from, allowed).contains(&to),
            DepKind::Dev => {
                from == to
                    || reachable(from, allowed).contains(to)
                    || dev_exceptions
                        .iter()
                        .any(|&(krate, dependency, _)| krate == from && dependency == to)
            }
        };
        if !ok {
            violations.push(format!(
                "{from} has a {} on {to}, which the layering does not allow (ALLOWED_DEPS, \
                 DEV_DEP_EXCEPTIONS)",
                kind.label()
            ));
        }
    }
    violations
}

#[cfg(test)]
mod tests;
