//! `cargo xtask families [--pack DIR] [--check]` (the owner's audit D05): writes the block and
//! appearance files of the pack's families (`<pack>/families/*.ron`) or checks them, through
//! `game_content`'s `families` example (this crate is std only, it cannot expand nor load a
//! pack), as `content-report` does. Part of `cargo xtask ci` (`--check`).

use crate::content_report::absolute;
use crate::{Result, cargo};

pub const USAGE: &str = "families [--pack DIR] [--check]\n  writes the block and appearance files of the pack's families (default content/mossholm_survival,\n  families/*.ron) and loads the pack; --check writes nothing and fails on a missing,\n  different or orphaned generated file, or a hand-written file where a member goes";

pub fn run(args: &[String]) -> Result<()> {
    let cwd = std::env::current_dir().map_err(|e| format!("current folder: {e}"))?;
    let mut forwarded = Vec::new();
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--check" => forwarded.push(flag.clone()),
            "--pack" => {
                let value = args
                    .next()
                    .ok_or(format!("families: --pack needs a folder\n{USAGE}"))?;
                forwarded.push(flag.clone());
                forwarded.push(absolute(value, &cwd));
            }
            other => return Err(format!("families: unknown argument `{other}`\n{USAGE}")),
        }
    }
    let mut command = vec![
        "run",
        "--quiet",
        "-p",
        "game_content",
        "--example",
        "families",
        "--",
    ];
    command.extend(forwarded.iter().map(String::as_str));
    cargo(&command)
}
