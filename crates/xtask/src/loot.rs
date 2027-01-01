//! `cargo xtask loot <block[state]> [options]` (ADR 0092): how what a block gives when it goes is drawn, entry
//! by entry, with the content folder's packs; without a block, what all of them give on average, written to a file or
//! compared with one. The work is `game_server`'s `loot` example (this crate is std
//! only): this runs it with `cargo run`, the content folder and the files made absolute first since cargo runs it from the
//! repository root.

use std::path::Path;

use crate::content_report::absolute;
use crate::{Result, cargo};

pub const USAGE: &str = "loot <block[state]> [--by WAY] [--tool ITEM] [--biome NAME] [--table NAME] [--seed N] [--times N]\n     [--pack ID]... [--content DIR]\n  how what a block gives when it goes is drawn (its `drops`, ADR 0092): each entry passed over and why, each\n  number drawn against its chance, where the reading stops, what comes out. WAY: broken (by default),\n  unsupported, washed, landed, crushed, changed, hunted. --times: over that many blocks, how much and how often.\n  --table: a table read in place of what the block says. --pack: an add-on pack loaded too\nloot [--yields FILE] [--against FILE] [--pack ID]... [--content DIR]\n  what every block and table gives on average: --yields writes it, --against tells what changed since such a file,\n  under the table it comes from";

/// The options that take a value, passed on as they are.
const OPTIONS: [&str; 7] = [
    "--by", "--tool", "--biome", "--table", "--seed", "--times", "--pack",
];
/// Those that take a path.
const PATHS: [&str; 3] = ["--content", "--yields", "--against"];

pub fn run(args: &[String]) -> Result<()> {
    let cwd = std::env::current_dir().map_err(|e| format!("current folder: {e}"))?;
    let forwarded = example_args(args, &cwd)?;
    let mut command = vec![
        "run",
        "--quiet",
        "-p",
        "game_server",
        "--example",
        "loot",
        "--",
    ];
    command.extend(forwarded.iter().map(String::as_str));
    cargo(&command)
}

/// The example's arguments: the block first, then the options, the content folder absolute against `cwd`.
fn example_args(args: &[String], cwd: &Path) -> Result<Vec<String>> {
    let mut block = None;
    let mut options = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if !arg.starts_with("--") {
            if block.replace(arg.clone()).is_some() {
                return Err(format!("loot: one block only, not `{arg}` too\n{USAGE}"));
            }
            continue;
        }
        let is_path = PATHS.contains(&arg.as_str());
        if !is_path && !OPTIONS.contains(&arg.as_str()) {
            return Err(format!("loot: unknown option `{arg}`\n{USAGE}"));
        }
        let value = (args.next()).ok_or(format!("loot: {arg} needs a value\n{USAGE}"))?;
        let value = if is_path {
            absolute(value, cwd)
        } else {
            value.clone()
        };
        options.extend([arg.clone(), value]);
    }
    let of_all = (options.iter()).any(|option| option == "--yields" || option == "--against");
    if block.is_some() == of_all {
        let why = if of_all {
            "a block, or every one of them"
        } else {
            "which block?"
        };
        return Err(format!("loot: {why}\n{USAGE}"));
    }
    Ok(block.into_iter().chain(options).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|&a| a.to_owned()).collect()
    }

    #[test]
    fn the_block_comes_first_and_what_is_not_an_option_is_refused() {
        let cwd = std::env::temp_dir();
        let content = cwd.join("x").display().to_string();
        assert_eq!(
            example_args(
                &strings(&["--tool", "a:b", "n:c[d=e]", "--content", "x"]),
                &cwd
            )
            .unwrap(),
            ["n:c[d=e]", "--tool", "a:b", "--content", &content]
        );
        let old = cwd.join("old.ron").display().to_string();
        assert_eq!(
            example_args(&strings(&["--against", "old.ron", "--pack", "m"]), &cwd).unwrap(),
            ["--against", &old, "--pack", "m"]
        );
        for bad in [
            &[][..],
            &["a", "--yields", "x"],
            &["a", "b"],
            &["a", "--seed"],
            &["a", "--out", "x"],
            &["--by", "washed"],
        ] {
            assert!(example_args(&strings(bad), &cwd).is_err(), "{bad:?}");
        }
    }
}
