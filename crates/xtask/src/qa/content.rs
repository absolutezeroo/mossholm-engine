//! `cargo xtask qa content [pack]`: what the item files of a pack promise, played, and what nobody checked. The work is
//! `game_server`'s `pack_lab` example (this crate is std only): this runs it with `cargo run`, the content folder made
//! absolute first since cargo runs it from the repository root.

use std::path::Path;

use super::USAGE;
use crate::content_report::absolute;
use crate::{Result, cargo};

/// Runs it; all it found is kept under `root`, in `content/<pack>.json`.
pub(super) fn run(root: &Path, args: &[String]) -> Result<()> {
    let cwd = std::env::current_dir().map_err(|e| format!("current folder: {e}"))?;
    let forwarded = example_args(args, &cwd)?;
    let out = root.join("content").display().to_string();
    let mut command = vec![
        "run",
        "--quiet",
        "-p",
        "game_server",
        "--example",
        "pack_lab",
        "--",
    ];
    command.extend(forwarded.iter().map(String::as_str));
    command.extend(["--out", &out]);
    cargo(&command)
}

/// The example's arguments: the pack, if one is named, then the content folder, absolute against `cwd`.
fn example_args(args: &[String], cwd: &Path) -> Result<Vec<String>> {
    let (mut pack, mut options) = (None, Vec::new());
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg == "--content" {
            let value =
                (args.next()).ok_or(format!("qa content: {arg} needs a folder\n{USAGE}"))?;
            options.extend([arg.clone(), absolute(value, cwd)]);
        } else if arg.starts_with("--") {
            return Err(format!("qa content: unknown option `{arg}`\n{USAGE}"));
        } else if pack.replace(arg.clone()).is_some() {
            return Err(format!(
                "qa content: one pack only, not `{arg}` too\n{USAGE}"
            ));
        }
    }
    Ok(pack.into_iter().chain(options).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|&a| a.to_owned()).collect()
    }

    #[test]
    fn the_pack_and_the_folder_are_handed_on() {
        let cwd = std::env::temp_dir();
        let folder = cwd.join("c").display().to_string();
        let args = |args: &[&str]| example_args(&strings(args), &cwd);
        let both = ["mymod", "--content", &folder];
        assert_eq!(args(&["mymod", "--content", "c"]).unwrap(), both);
        assert_eq!(args(&["--content", "c", "mymod"]).unwrap(), both);
        assert!(args(&[]).unwrap().is_empty(), "the game's own pack");
        for bad in [
            &["mymod", "other"][..],
            &["mymod", "--times", "3"],
            &["--content"],
        ] {
            assert!(args(bad).is_err(), "{bad:?}");
        }
    }
}
