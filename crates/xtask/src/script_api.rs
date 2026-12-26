//! `cargo xtask script-api [--check]`: writes the WIT package, the Luau definition file and the
//! reference of the script API, or checks them, through `game_content`'s `script_api` example
//! (this crate is std only). Part of `cargo xtask ci` (`--check`).

use crate::{Result, cargo};

pub fn run(check: bool) -> Result<()> {
    let mut command = vec![
        "run",
        "--quiet",
        "-p",
        "game_content",
        "--example",
        "script_api",
        "--",
    ];
    if check {
        command.push("--check");
    }
    cargo(&command)
}
