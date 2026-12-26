//! `cargo xtask mod-test <id> [--content DIR]` (ADR 0050): a mod's content and scripts loaded as
//! the server loads them, without a world, then its scenarios, `<id>/tests/*.ron`. The work is
//! `game_server`'s `mod_test` example (this crate is std only): this runs it with `cargo run`.

use std::path::Path;

use crate::content_report::absolute;
use crate::{Result, cargo};

pub const USAGE: &str = "mod-test <id> [--content DIR]\n  a mod's content and scripts loaded as the server does (content folder default content/), what\n  each script hears and adds, then the scenarios of <id>/tests/; non-zero on any failure";

pub fn run(args: &[String]) -> Result<()> {
    let cwd = std::env::current_dir().map_err(|e| format!("current folder: {e}"))?;
    let forwarded = example_args(args, &cwd)?;
    let mut command = vec![
        "run",
        "--quiet",
        "-p",
        "game_server",
        "--example",
        "mod_test",
        "--",
    ];
    command.extend(forwarded.iter().map(String::as_str));
    cargo(&command)
}

/// The example's arguments: the mod first, then `--content DIR`, absolute against `cwd`.
fn example_args(args: &[String], cwd: &Path) -> Result<Vec<String>> {
    let mut id = None;
    let mut content = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--content" => {
                let value = args
                    .next()
                    .ok_or(format!("mod-test: --content needs a folder\n{USAGE}"))?;
                content = Some(absolute(value, cwd));
            }
            flag if flag.starts_with("--") => {
                return Err(format!("mod-test: unknown option `{flag}`\n{USAGE}"));
            }
            value if id.is_none() => id = Some(value.to_owned()),
            other => return Err(format!("mod-test: one mod only, not `{other}`\n{USAGE}")),
        }
    }
    let id = id.ok_or(format!("mod-test: which mod?\n{USAGE}"))?;
    let mut forwarded = vec![id];
    if let Some(content) = content {
        forwarded.extend(["--content".to_owned(), content]);
    }
    Ok(forwarded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_content_is_made_absolute_and_the_rest_refused() {
        let cwd = std::env::temp_dir();
        let strings =
            |args: &[&str]| -> Vec<String> { args.iter().map(|&a| a.to_owned()).collect() };
        assert_eq!(
            example_args(&strings(&["--content", "c", "shop"]), &cwd).unwrap(),
            [
                "shop".to_owned(),
                "--content".to_owned(),
                cwd.join("c").display().to_string()
            ]
        );
        for bad in [&[][..], &["a", "b"], &["a", "--content"], &["a", "--x"]] {
            assert!(example_args(&strings(bad), &cwd).is_err(), "{bad:?}");
        }
    }
}
