//! The licences of the libraries linked into the executables, as one text: nearly all of them ask
//! that their notice goes with the program. Read from the dependency graph (`cargo tree`: what is
//! linked, not every package of `Cargo.lock`) and from the licence files each package comes with.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use crate::json::Json;
use crate::{Result, output};

/// How the name of a licence file, or of a folder of them, begins (lower case).
const NAMES: &[&str] = &[
    "license",
    "licence",
    "copying",
    "copyright",
    "notice",
    "unlicense",
];

/// The terms of the MIT licence, for a package that says it is under it and has no file: they are
/// the same for everyone but the names above them. MIT-0 is the same without its middle paragraph.
const MIT: [&str; 3] = [
    "Permission is hereby granted, free of charge, to any person obtaining a copy of this software \
     and associated documentation files (the \"Software\"), to deal in the Software without \
     restriction, including without limitation the rights to use, copy, modify, merge, publish, \
     distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the \
     Software is furnished to do so",
    ", subject to the following conditions:\n\nThe above copyright notice and this permission \
     notice shall be included in all copies or substantial portions of the Software",
    ".\n\nTHE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, \
     INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR \
     PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR \
     ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, \
     ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE \
     SOFTWARE.",
];

/// A library of the graph.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Package {
    /// `name version`.
    id: String,
    name: String,
    license: String,
    repository: String,
    authors: Vec<String>,
    folder: PathBuf,
    /// The licence file its manifest names, when it has a name of its own.
    license_file: Option<String>,
}

/// The licences of everything linked into `executables` (packages of the workspace), and those of
/// the files built into them. An error names every library whose licence has no text.
pub fn text(root: &Path, metadata: &Json, executables: &[&str]) -> Result<String> {
    let mut linked = BTreeSet::new();
    for package in executables {
        let tree = output(
            "cargo",
            &[
                "tree",
                "--locked",
                "--package",
                package,
                "--edges",
                "normal",
                "--prefix",
                "none",
                "--format",
                "{p}",
            ],
        )?;
        linked.extend(tree.lines().filter_map(package_id));
    }
    let packages = packages(metadata, &linked)?;
    let mut texts: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut add = |text: String, of: &str| {
        let users = texts.entry(text).or_default();
        if users.last().is_none_or(|last| last != of) {
            users.push(of.to_owned());
        }
    };
    let mut without_file = Vec::new();
    for package in &packages {
        let files = license_files(package)?;
        if files.is_empty() {
            without_file.push(package);
        }
        for text in files {
            add(text, &package.id);
        }
    }
    let mut missing = Vec::new();
    for package in without_file {
        match terms(package) {
            Some(text) => add(text, &package.id),
            None => missing.push(format!("{} ({})", package.id, package.license)),
        }
    }
    for (file, text) in built_in(root)? {
        add(text, &file);
    }
    if !missing.is_empty() {
        return Err(format!(
            "libraries that come without the text of their licence, which this tool does not know \
             (add its terms to crates/xtask/src/dist/notices.rs):\n  {}",
            missing.join("\n  ")
        ));
    }
    Ok(compose(&packages, &texts))
}

/// `name version` of a line of `cargo tree` (`name v1.2.3 (path) (*)`).
fn package_id(line: &str) -> Option<String> {
    let mut words = line.split_whitespace();
    let name = words.next()?;
    let version = words.next()?.strip_prefix('v')?;
    Some(format!("{name} {version}"))
}

/// The libraries of `linked`, sorted; the workspace's own crates (no `source`) are the game.
fn packages(metadata: &Json, linked: &BTreeSet<String>) -> Result<Vec<Package>> {
    let all = metadata
        .get("packages")
        .and_then(Json::as_array)
        .ok_or("cargo metadata: no `packages` array")?;
    let mut found = Vec::new();
    for package in all {
        let text = |key: &str| package.get(key).and_then(Json::as_str).map(str::to_owned);
        let (Some(name), Some(version)) = (text("name"), text("version")) else {
            return Err("cargo metadata: a package without name or version".to_owned());
        };
        let id = format!("{name} {version}");
        if !linked.contains(&id) || text("source").is_none() {
            continue;
        }
        let manifest = text("manifest_path").ok_or(format!("{id}: no `manifest_path`"))?;
        let folder = Path::new(&manifest).parent().map(Path::to_path_buf);
        let authors = package.get("authors").and_then(Json::as_array);
        found.push(Package {
            license: text("license").unwrap_or_else(|| "see its text".to_owned()),
            repository: text("repository").unwrap_or_default(),
            authors: (authors.into_iter().flatten())
                .filter_map(|author| author.as_str().map(str::to_owned))
                .collect(),
            folder: folder.ok_or(format!("{id}: no folder"))?,
            license_file: text("license_file"),
            name,
            id,
        });
    }
    found.sort_by(|a, b| a.id.cmp(&b.id));
    if found.is_empty() {
        return Err(
            "no library in the graph: `cargo tree` and `cargo metadata` disagree".to_owned(),
        );
    }
    Ok(found)
}

/// The licence texts `package` comes with, the bundled C libraries' in its subfolders included.
fn license_files(package: &Package) -> Result<Vec<String>> {
    let mut paths = Vec::new();
    find_licenses(&package.folder, false, &mut paths)?;
    if let Some(named) = &package.license_file {
        let named = package.folder.join(named);
        if named.is_file() && !paths.contains(&named) {
            paths.push(named);
        }
    }
    paths.sort();
    paths.iter().map(|path| read(path)).collect()
}

fn find_licenses(folder: &Path, all: bool, found: &mut Vec<PathBuf>) -> Result<()> {
    let failed = |e: std::io::Error| format!("reading {}: {e}", folder.display());
    for entry in fs::read_dir(folder).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        let named = is_license(&entry.file_name().to_string_lossy());
        let path = entry.path();
        if path.is_dir() {
            find_licenses(&path, named, found)?;
        } else if named || all {
            found.push(path);
        }
    }
    Ok(())
}

/// Not a source file about licences (`license.rs`).
fn is_license(name: &str) -> bool {
    let name = name.to_lowercase();
    NAMES.iter().any(|start| name.starts_with(start)) && !name.ends_with(".rs")
}

/// A text, whatever its line ends, so that two copies of one licence are one.
fn read(path: &Path) -> Result<String> {
    let bytes = fs::read(path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    Ok(lines.join("\n").trim_matches('\n').to_owned())
}

/// The terms of a package without licence file, from the licence its manifest names.
fn terms(package: &Package) -> Option<String> {
    let names: Vec<&str> = package
        .license
        .split(|c: char| c.is_whitespace() || "/()".contains(c))
        .collect();
    let holders = if package.authors.is_empty() {
        format!("the contributors of {}", package.name)
    } else {
        // Without their addresses.
        let names: Vec<&str> = (package.authors.iter())
            .map(|author| author.split('<').next().unwrap_or(author).trim())
            .collect();
        names.join(", ")
    };
    let [permission, condition, warranty] = MIT;
    if names.contains(&"MIT") {
        Some(format!(
            "MIT License\n\nCopyright (c) {holders}\n\n{permission}{condition}{warranty}"
        ))
    } else if names.contains(&"MIT-0") {
        Some(format!(
            "MIT No Attribution\n\nCopyright (c) {holders}\n\n{permission}{warranty}"
        ))
    } else if names.contains(&"Apache-2.0") {
        Some(format!(
            "Copyright (c) {holders}\n\nLicensed under the Apache License, Version 2.0: its text is \
             in this file (\"Apache License, Version 2.0, January 2004\"), and at \
             https://www.apache.org/licenses/LICENSE-2.0"
        ))
    } else {
        None
    }
}

/// The licences beside the files built into the executables (a font), by their path.
fn built_in(root: &Path) -> Result<Vec<(String, String)>> {
    let listed = output("git", &["ls-files", "--", "crates/*LICENSE*"])?;
    listed
        .lines()
        .map(|path| Ok((path.to_owned(), read(&root.join(path))?)))
        .collect()
}

fn compose(packages: &[Package], texts: &BTreeMap<String, Vec<String>>) -> String {
    let mut out = String::from(
        "The libraries built into the executables of Mossholm, with their licences. The code \
         adapted from other projects is in THIRD_PARTY_NOTICES.md. Written by `cargo xtask \
         dist`.\n\n",
    );
    for package in packages {
        let _ = writeln!(
            out,
            "{}  {}  {}",
            package.id, package.license, package.repository
        );
    }
    // By their first user, not by their first words: the list above and the texts go together.
    let mut sorted: Vec<(&Vec<String>, &String)> = texts.iter().map(|(t, of)| (of, t)).collect();
    sorted.sort();
    for (of, text) in sorted {
        let _ = write!(
            out,
            "\n{}\n{}\n{}\n\n{text}\n",
            "=".repeat(80),
            of.join(", "),
            "=".repeat(80)
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(name: &str, license: &str, authors: &[&str]) -> Package {
        Package {
            id: format!("{name} 1.0.0"),
            name: name.to_owned(),
            license: license.to_owned(),
            repository: format!("https://example.org/{name}"),
            authors: authors.iter().map(|a| (*a).to_owned()).collect(),
            folder: PathBuf::new(),
            license_file: None,
        }
    }

    #[test]
    fn a_line_of_the_tree_names_its_package() {
        let id = |line| package_id(line).unwrap();
        assert_eq!(
            id("serde_derive v1.0.2 (proc-macro) (*)"),
            "serde_derive 1.0.2"
        );
        assert_eq!(id("game v0.0.0 (/somewhere/crates/game)"), "game 0.0.0");
        assert_eq!(package_id(""), None);
    }

    #[test]
    fn only_the_linked_libraries_are_kept_and_not_the_games_own_crates() {
        let metadata = Json::parse(
            r#"{"packages": [
                {"name": "b", "version": "2.0.0", "source": "registry", "license": "MIT",
                 "manifest_path": "/reg/b/Cargo.toml", "authors": ["B <b@example.org>"],
                 "license_file": null, "repository": null},
                {"name": "a", "version": "1.0.0", "source": "registry", "license": null,
                 "manifest_path": "/reg/a/Cargo.toml", "authors": [], "license_file": "TERMS",
                 "repository": "https://example.org/a"},
                {"name": "game", "version": "0.1.0", "source": null,
                 "manifest_path": "/game/Cargo.toml", "authors": []},
                {"name": "unused", "version": "1.0.0", "source": "registry",
                 "manifest_path": "/reg/unused/Cargo.toml", "authors": []}
            ]}"#,
        )
        .unwrap();
        let linked = BTreeSet::from(["a 1.0.0", "b 2.0.0", "game 0.1.0"].map(str::to_owned));
        let found = packages(&metadata, &linked).unwrap();
        let ids: Vec<&str> = found.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["a 1.0.0", "b 2.0.0"]);
        assert_eq!(found[0].license_file.as_deref(), Some("TERMS"));
        assert_eq!(found[1].folder, Path::new("/reg/b"));
    }

    #[test]
    fn a_package_without_licence_file_gets_the_terms_it_names() {
        let mit = terms(&package(
            "a",
            "Apache-2.0/MIT",
            &["Ann <ann@example.org>", "Bo"],
        ))
        .unwrap();
        assert!(mit.contains("Copyright (c) Ann, Bo\n"), "{mit}");
        assert!(mit.contains("The above copyright notice"), "{mit}");
        let free = terms(&package("b", "MIT-0", &[])).unwrap();
        assert!(free.contains("the contributors of b"), "{free}");
        assert!(!free.contains("The above copyright notice"), "{free}");
        assert!(free.contains("do so.\n\nTHE SOFTWARE"), "{free}");
        let apache = terms(&package("c", "Apache-2.0", &[])).unwrap();
        assert!(apache.contains("Version 2.0"), "{apache}");
        assert_eq!(terms(&package("d", "Odd-1.0", &["D"])), None);
    }

    #[test]
    fn licence_files_are_known_by_their_names() {
        for name in [
            "LICENSE-MIT",
            "License.txt",
            "COPYING",
            "NOTICE",
            "UNLICENSE",
        ] {
            assert!(is_license(name), "{name}");
        }
        for name in ["README.md", "license.rs", "src"] {
            assert!(!is_license(name), "{name}");
        }
    }

    #[test]
    fn a_text_shared_by_several_libraries_is_written_once() {
        let packages = [package("a", "MIT", &[]), package("b", "MIT", &[])];
        let texts = BTreeMap::from([
            (
                "Terms of both".to_owned(),
                vec!["a 1.0.0".to_owned(), "b 1.0.0".to_owned()],
            ),
            ("A notice of b".to_owned(), vec!["b 1.0.0".to_owned()]),
        ]);
        let text = compose(&packages, &texts);
        assert_eq!(text.matches("Terms of both").count(), 1);
        assert!(text.contains("\na 1.0.0, b 1.0.0\n"), "{text}");
        assert!(
            text.contains("a 1.0.0  MIT  https://example.org/a\n"),
            "{text}"
        );
        assert!(
            text.find("Terms of both") < text.find("A notice of b"),
            "{text}"
        );
    }
}
