//! `cargo xtask world-check <world dir> [--content DIR]` (ADR 0037): what a world needs before it
//! opens with the current packs, without opening it. The check is `game_server`'s `world_check`
//! example (this crate is std only, it cannot read a world): this runs it with `cargo run`,
//! paths made absolute first since cargo runs it from the repository root. It never migrates
//! nor writes, refuses a world another process holds, and exits non-zero when the world needs
//! an action (missing content, a removal interrupted, unreadable chunks).

use std::path::Path;

use crate::content_report::absolute;
use crate::{Result, cargo};

pub const USAGE: &str = "world-check <world dir> [--content DIR]\n  what a world needs before it opens with the content folder's packs (the server's content_dir,\n  default content/), without opening it: missing blocks with their cells and chunks, mixed cells with a missing half,\n  unreadable chunks, a removal interrupted, the backups, and the stacks the packs no longer let be so large; non-zero when action is needed";

pub fn run(args: &[String]) -> Result<()> {
    let cwd = std::env::current_dir().map_err(|e| format!("current folder: {e}"))?;
    let forwarded = example_args(args, &cwd)?;
    let mut command = vec![
        "run",
        "--quiet",
        "-p",
        "game_server",
        "--example",
        "world_check",
        "--",
    ];
    command.extend(forwarded.iter().map(String::as_str));
    cargo(&command)
}

/// The example's arguments: the world folder first, then `--content DIR`, every path absolute
/// against `cwd`.
fn example_args(args: &[String], cwd: &Path) -> Result<Vec<String>> {
    let mut world = None;
    let mut content = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--content" => {
                let value = args
                    .next()
                    .ok_or(format!("world-check: --content needs a folder\n{USAGE}"))?;
                content = Some(absolute(value, cwd));
            }
            flag if flag.starts_with("--") => {
                return Err(format!("world-check: unknown option `{flag}`\n{USAGE}"));
            }
            value if world.is_none() => world = Some(absolute(value, cwd)),
            other => {
                return Err(format!(
                    "world-check: one world only, not `{other}`\n{USAGE}"
                ));
            }
        }
    }
    let world = world.ok_or(format!("world-check: which world?\n{USAGE}"))?;
    let mut forwarded = vec![world];
    if let Some(content) = content {
        forwarded.extend(["--content".to_owned(), content]);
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
    fn the_world_and_the_content_are_made_absolute_and_the_rest_refused() {
        let cwd = std::env::temp_dir();
        let at = |name: &str| cwd.join(name).display().to_string();
        assert_eq!(
            example_args(&strings(&["worlds/a", "--content", "content/x"]), &cwd).unwrap(),
            [at("worlds/a"), "--content".to_owned(), at("content/x")]
        );
        assert_eq!(
            example_args(&strings(&["--content", "p", "w"]), &cwd).unwrap(),
            [at("w"), "--content".to_owned(), at("p")]
        );
        for bad in [
            &[][..],
            &["a", "b"],
            &["a", "--content"],
            &["a", "--out", "x"],
        ] {
            assert!(example_args(&strings(bad), &cwd).is_err(), "{bad:?}");
        }
    }
}
