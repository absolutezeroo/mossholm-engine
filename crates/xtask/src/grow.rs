//! `cargo xtask grow [--check]` (forests stage G1, ADR 0015 amendment of 2026-12-21): grows the
//! program libraries `tools/grower/*.ron` describe into their packs, or checks them, through
//! `game_content`'s `grow_programs` example (this crate is std only), as `families` does. Part
//! of `cargo xtask ci` (`--check`): a library is exactly what its settings grow.

use crate::{Result, cargo};

pub const USAGE: &str = "grow [--check]\n  grows the program libraries of tools/grower/*.ron into their packs\n  (content/<pack>/programs/); --check writes nothing and fails on a missing or different library";

pub fn run(args: &[String]) -> Result<()> {
    let mut forwarded = Vec::new();
    for flag in args {
        match flag.as_str() {
            "--check" => forwarded.push(flag.as_str()),
            other => return Err(format!("grow: unknown argument `{other}`\n{USAGE}")),
        }
    }
    let mut command = vec![
        "run",
        "--quiet",
        "-p",
        "game_content",
        "--example",
        "grow_programs",
        "--",
    ];
    command.extend(forwarded);
    cargo(&command)
}
