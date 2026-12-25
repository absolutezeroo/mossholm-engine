//! `cargo xtask content-report`: the content report of a content folder, off-game (owner's audit V3, D05,
//! D11 and D12's O01): ids, preimage bytes, longest keys and texture layers against their caps,
//! per block type and per state, with each type's file, what changed since a report written
//! earlier, the server's start-up checks (appearances, `worldgen.ron`, the registry snapshot; a
//! failed one exits non-zero) and warnings (components that do nothing on their block). The report
//! is built by `game_content`'s `content_report` example (this crate is std only, it cannot load a
//! pack): this runs it with `cargo run`, paths made absolute first since cargo runs it from the
//! repository root.

use std::path::{Path, PathBuf};

use crate::{Result, cargo};

pub const USAGE: &str = "content-report [--content DIR] [--game ID] [--out FILE] [--against FILE]\n  the content report of the game of a content folder (default content/; --game when it holds\n  several) and of every pack made for it: ids, preimage bytes, longest keys,\n  texture layers, per block type and state, and the server's start-up checks (appearances,\n  worldgen.ron, player character, snapshot, options, languages), then warnings (components that\n  do nothing on their block, families whose blocks are not written, texts missing or unknown in a\n  language); --out writes it as RON (only when every check passes), --against\n  lists what changed since such a file, risks marked";

pub fn run(args: &[String]) -> Result<()> {
    let cwd = std::env::current_dir().map_err(|e| format!("current folder: {e}"))?;
    let forwarded = example_args(args, &cwd)?;
    let mut command = vec![
        "run",
        "--quiet",
        "-p",
        "game_content",
        "--example",
        "content_report",
        "--",
    ];
    command.extend(forwarded.iter().map(String::as_str));
    cargo(&command)
}

/// `value` as an absolute path: as is when it already is one, else against `cwd`.
pub(crate) fn absolute(value: &str, cwd: &Path) -> String {
    let path = PathBuf::from(value);
    if path.is_absolute() {
        path
    } else {
        cwd.join(path)
    }
    .display()
    .to_string()
}

/// The example's arguments: each known option with its value, a relative path made absolute
/// against `cwd` (the shell's folder, not the repository root cargo runs the example from).
pub(crate) fn example_args(args: &[String], cwd: &Path) -> Result<Vec<String>> {
    let mut forwarded = Vec::new();
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--content" | "--out" | "--against" => {
                let value = args
                    .next()
                    .ok_or(format!("content-report: {flag} needs a path\n{USAGE}"))?;
                forwarded.push(flag.clone());
                forwarded.push(absolute(value, cwd));
            }
            "--game" => {
                let value = args
                    .next()
                    .ok_or(format!("content-report: --game needs a pack id\n{USAGE}"))?;
                forwarded.extend([flag.clone(), value.clone()]);
            }
            other => {
                return Err(format!(
                    "content-report: unknown argument `{other}`\n{USAGE}"
                ));
            }
        }
    }
    Ok(forwarded)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|&a| a.to_owned()).collect()
    }

    #[test]
    fn relative_paths_are_made_absolute_and_unknown_arguments_refused() {
        let cwd = std::env::temp_dir();
        let absolute = cwd.join("old.ron").display().to_string();
        let forwarded = example_args(
            &strings(&["--against", "old.ron", "--content", &absolute]),
            &cwd,
        )
        .unwrap();
        assert_eq!(
            forwarded,
            strings(&["--against", &absolute, "--content", &absolute])
        );
        assert!(example_args(&[], &cwd).unwrap().is_empty());
        assert!(example_args(&strings(&["--out"]), &cwd).is_err());
        // A pack id is no path.
        let game = strings(&["--game", "stone_age"]);
        assert_eq!(example_args(&game, &cwd).unwrap(), game);
        assert!(example_args(&strings(&["--seed", "1"]), &cwd).is_err());
    }
}
