//! The formats that leave the program, each version of them pinned to its bytes (audit 2,
//! QUALITE-03). [`super::protocol_check`] compares two commits, so a push that broke the rule is
//! forgotten by the next one, and it runs only where a base branch is. This compares the golden
//! files with `pins.txt`, which says at which versions each one had which content: whatever the
//! history, bytes that changed at the same version are an error, in the ordinary test run too.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use crate::env_check::relative_path;
use crate::perf::machine::fnv1a;
use crate::{Result, workspace_root};

const PINS: &str = "crates/xtask/src/protocol_check/pins.txt";
const CHANGELOG: &str = "crates/game_protocol/PROTOCOL_CHANGELOG.md";

const HEADER: &str = "\
# The golden bytes of every format that leaves the program, pinned to the versions they were written
# at (audit 2, QUALITE-03): format, versions, fingerprint, file. Written by `cargo xtask
# protocol-check --pin`, which refuses changed bytes at an unchanged version; never by hand.
# A version that is not merged yet may change again: take this file back from the main branch first.
";

/// A constant holding a format's version, and its file.
type Version = (&'static str, &'static str);

const PROTOCOL: Version = ("PROTOCOL_VERSION", "crates/game_protocol/src/lib.rs");

/// A format, the versions a change of its bytes increments (all of them), and where its golden
/// bytes are (folders of snapshots, and files).
struct Format {
    name: &'static str,
    versions: &'static [Version],
    goldens: &'static [&'static str],
}

const FORMATS: &[Format] = &[
    Format {
        name: "protocol",
        versions: &[PROTOCOL],
        goldens: super::PROTOCOL_GOLDENS,
    },
    // On the disk too.
    Format {
        name: "chunk",
        versions: &[
            (
                "CHUNK_FORMAT_VERSION",
                "crates/game_voxel/src/chunk/codec.rs",
            ),
            PROTOCOL,
        ],
        goldens: super::CHUNK_GOLDENS,
    },
    Format {
        name: "far-tile",
        versions: &[
            ("TILE_FORMAT_VERSION", "crates/game_voxel/src/far.rs"),
            PROTOCOL,
        ],
        goldens: &["crates/game_voxel/tests/far_golden.rs"],
    },
];

/// A golden file at the versions of its format.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Pin {
    format: String,
    versions: Vec<u32>,
    fingerprint: String,
    path: String,
}

/// Compares the goldens with the pins; with `write`, pins them again when the versions allow it.
pub fn run(write: bool) -> Result<()> {
    let root = workspace_root();
    let now = current(&root)?;
    changelog_tells(&root)?;
    let text = fs::read_to_string(root.join(PINS)).map_err(|e| format!("reading {PINS}: {e}"))?;
    let pinned = parse(&text)?;
    let broken = broken(&pinned, &now);
    if !broken.is_empty() {
        return Err(format!(
            "golden bytes changed without a new version:\n  {}",
            broken.join("\n  ")
        ));
    }
    if write {
        fs::write(root.join(PINS), written(&now)).map_err(|e| format!("writing {PINS}: {e}"))?;
        println!("xtask: {} golden files pinned in {PINS}", now.len());
        return Ok(());
    }
    if pinned != now {
        return Err(format!(
            "{PINS} is not up to date (a new version, or a golden added or removed): `cargo xtask \
             protocol-check --pin`"
        ));
    }
    println!("xtask: every golden is the one of its format's version");
    Ok(())
}

/// Every golden file as it is now, in the order of `pins.txt`.
fn current(root: &Path) -> Result<Vec<Pin>> {
    let mut pins = Vec::new();
    for format in FORMATS {
        let versions = (format.versions.iter())
            .map(|(name, file)| {
                let text = fs::read_to_string(root.join(file))
                    .map_err(|e| format!("reading {file}: {e}"))?;
                version(&text, name).ok_or_else(|| format!("{file}: no constant {name}"))
            })
            .collect::<Result<Vec<u32>>>()?;
        for golden in format.goldens {
            let path = root.join(golden);
            let mut files = Vec::new();
            if path.is_dir() {
                let failed = |e: std::io::Error| format!("reading {golden}: {e}");
                for entry in fs::read_dir(&path).map_err(failed)? {
                    let file = entry.map_err(failed)?.path();
                    // Not insta's `.snap.new`.
                    if file
                        .extension()
                        .is_some_and(|extension| extension == "snap")
                    {
                        files.push(file);
                    }
                }
                files.sort();
            } else {
                files.push(path);
            }
            for file in files {
                let text = fs::read_to_string(&file)
                    .map_err(|e| format!("reading {}: {e}", file.display()))?;
                let path = relative_path(root, &file);
                pins.push(Pin {
                    format: format.name.to_owned(),
                    versions: versions.clone(),
                    fingerprint: format!("{:016x}", fnv1a(content(&path, &text).as_bytes())),
                    path,
                });
            }
        }
    }
    Ok(pins)
}

/// The value of `pub const <name>: ... = <value>;`.
fn version(text: &str, name: &str) -> Option<u32> {
    let start = format!("pub const {name}:");
    let line = text.lines().find(|line| line.starts_with(&start))?;
    let (_, value) = line.split_once('=')?;
    value.trim().trim_end_matches(';').parse().ok()
}

/// What counts in a golden file: a snapshot without its header (insta writes where the test is),
/// Rust without its comment lines and its layout.
fn content(path: &str, text: &str) -> String {
    if path.ends_with(".snap") {
        let lines: Vec<&str> = text.lines().collect();
        let header_end = lines.iter().skip(1).position(|line| *line == "---");
        return lines[header_end.map_or(0, |at| at + 2)..].join("\n");
    }
    text.lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .flat_map(str::split_whitespace)
        .collect()
}

fn parse(text: &str) -> Result<Vec<Pin>> {
    text.lines()
        .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
        .map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let &[format, versions, fingerprint, path] = fields.as_slice() else {
                return Err(format!("{PINS}: `{line}` has not four fields"));
            };
            let versions = versions
                .split('+')
                .map(|version| {
                    version
                        .parse()
                        .map_err(|e| format!("{PINS}: `{line}`: {e}"))
                })
                .collect::<Result<Vec<u32>>>()?;
            Ok(Pin {
                format: format.to_owned(),
                versions,
                fingerprint: fingerprint.to_owned(),
                path: path.to_owned(),
            })
        })
        .collect()
}

fn written(pins: &[Pin]) -> String {
    let mut out = HEADER.to_owned();
    for pin in pins {
        let versions: Vec<String> = pin.versions.iter().map(u32::to_string).collect();
        let _ = writeln!(
            out,
            "{} {} {} {}",
            pin.format,
            versions.join("+"),
            pin.fingerprint,
            pin.path
        );
    }
    out
}

/// The goldens whose bytes changed, or that are gone, while a version of their format did not go
/// up. A golden without a pin is new coverage: only to be pinned.
fn broken(pinned: &[Pin], now: &[Pin]) -> Vec<String> {
    let mut broken = Vec::new();
    for pin in pinned {
        let same_file = now.iter().find(|golden| golden.path == pin.path);
        if same_file.is_some_and(|golden| golden.fingerprint == pin.fingerprint) {
            continue;
        }
        let Some(format) = FORMATS.iter().find(|format| format.name == pin.format) else {
            broken.push(format!("{}: no format `{}`", pin.path, pin.format));
            continue;
        };
        let versions = now
            .iter()
            .find(|golden| golden.format == pin.format)
            .map_or(&[][..], |golden| &golden.versions[..]);
        for (at, (name, file)) in format.versions.iter().enumerate() {
            if versions.get(at) <= pin.versions.get(at) {
                broken.push(format!("{}: increment {name} ({file})", pin.path));
            }
        }
    }
    broken
}

/// The changelog has an entry for the version the code speaks.
fn changelog_tells(root: &Path) -> Result<()> {
    let read = |file: &str| {
        fs::read_to_string(root.join(file)).map_err(|e| format!("reading {file}: {e}"))
    };
    let (name, file) = PROTOCOL;
    let version = version(&read(file)?, name).ok_or(format!("{file}: no constant {name}"))?;
    let title = format!("## v{version} ");
    if read(CHANGELOG)?
        .lines()
        .any(|line| line.starts_with(&title))
    {
        Ok(())
    } else {
        Err(format!("{CHANGELOG} has no entry for v{version}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pin(format: &str, versions: &[u32], fingerprint: &str, path: &str) -> Pin {
        Pin {
            format: format.to_owned(),
            versions: versions.to_vec(),
            fingerprint: fingerprint.to_owned(),
            path: path.to_owned(),
        }
    }

    /// Runs in the ordinary tests, hence on every push: this check cannot be left out.
    #[test]
    fn every_golden_is_the_one_of_its_formats_version() {
        run(false).unwrap();
    }

    #[test]
    fn bytes_that_change_need_every_version_of_their_format() {
        let pinned = [
            pin("protocol", &[17], "aa", "p.snap"),
            pin("chunk", &[1, 17], "bb", "c.snap"),
        ];
        assert!(broken(&pinned, &pinned).is_empty());
        let changed = |protocol, chunk| {
            [
                pin("protocol", &[protocol], "aa", "p.snap"),
                pin("chunk", &[chunk, protocol], "cc", "c.snap"),
            ]
        };
        let both = broken(&pinned, &changed(17, 1));
        assert_eq!(both.len(), 2, "{both:?}");
        assert!(both[0].contains("CHUNK_FORMAT_VERSION"), "{both:?}");
        assert!(both[1].contains("PROTOCOL_VERSION"), "{both:?}");
        assert_eq!(broken(&pinned, &changed(17, 2)).len(), 1);
        assert!(broken(&pinned, &changed(18, 2)).is_empty());
    }

    #[test]
    fn a_golden_taken_away_needs_a_version_and_a_new_one_only_a_pin() {
        let one = pin("protocol", &[17], "aa", "p.snap");
        let other = pin("protocol", &[17], "bb", "q.snap");
        let both = [one.clone(), other];
        assert_eq!(broken(&both, std::slice::from_ref(&one)).len(), 1);
        assert!(broken(&[one], &both).is_empty());
    }

    #[test]
    fn the_file_reads_back() {
        let pins = [pin("chunk", &[1, 17], "00ff", "a/b.snap")];
        assert_eq!(parse(&written(&pins)).unwrap(), pins);
        assert!(parse("chunk 1 00ff\n").is_err());
        assert!(parse("chunk one 00ff a\n").is_err());
    }

    #[test]
    fn only_what_counts_is_read() {
        let snap = "---\nsource: a.rs\nexpression: x\n---\n01 02\n";
        assert_eq!(content("a.snap", snap), "01 02");
        assert_eq!(content("a.snap", &snap.replace('\n', "\r\n")), "01 02");
        assert_eq!(
            content("a.rs", "// why\nassert!(\n    1 == 1);\n"),
            "assert!(1==1);"
        );
        assert_eq!(version("x\npub const V: u8 = 3;\n", "V"), Some(3));
        assert_eq!(version("pub const VV: u8 = 3;\n", "V"), None);
    }
}
