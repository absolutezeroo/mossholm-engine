//! `cargo xtask world-report [options]` (`docs/specs/worldgen.md` step G0): the whole world drawn
//! and measured for one or several seeds, with the content's settings and, beside them, those of
//! another `worldgen.ron`. The work is `game_worldgen`'s `worldmap` example (this crate is std
//! only): this runs it with `cargo run --release`, paths made absolute first since cargo runs it
//! from the repository root. A change of the land is judged on it before it is committed.

use std::path::Path;

use crate::content_report::absolute;
use crate::{Result, cargo};

pub const USAGE: &str = "world-report [--seeds 42,7] [--against worldgen.ron] [--with PACK] [--content DIR] [--out DIR]\n  the whole world drawn from above and measured (seas, ponds, distance to the sea, heights, biomes and which touch, cost)\n  into DIR/report.md and one PNG a world (default target/world-report); --against puts another\n  settings file (an older version, a trial) beside the content's;\n  --with, once for each, adds what a pack changes of the land";

pub fn run(args: &[String]) -> Result<()> {
    let cwd = std::env::current_dir().map_err(|e| format!("current folder: {e}"))?;
    let forwarded = example_args(args, &cwd)?;
    let mut command = vec![
        "run",
        "--quiet",
        "--release",
        "-p",
        "game_worldgen",
        "--example",
        "worldmap",
        "--",
    ];
    command.extend(forwarded.iter().map(String::as_str));
    cargo(&command)
}

/// The example's arguments, every path absolute against `cwd`.
fn example_args(args: &[String], cwd: &Path) -> Result<Vec<String>> {
    let mut seeds = "42,7".to_owned();
    let mut out = "target/world-report".to_owned();
    let mut forwarded = Vec::new();
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        let mut value = || {
            args.next()
                .cloned()
                .ok_or(format!("world-report: {flag} needs a value\n{USAGE}"))
        };
        match flag.as_str() {
            "--seeds" => seeds = value()?,
            "--out" => out = value()?,
            "--against" => forwarded.extend(["--worldgen".to_owned(), absolute(&value()?, cwd)]),
            "--content" => forwarded.extend(["--content".to_owned(), absolute(&value()?, cwd)]),
            "--with" => forwarded.extend(["--with".to_owned(), value()?]),
            _ => return Err(format!("world-report: unknown option `{flag}`\n{USAGE}")),
        }
    }
    forwarded.extend([
        "--seeds".to_owned(),
        seeds,
        "--report".to_owned(),
        absolute(&out, cwd),
    ]);
    Ok(forwarded)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|&a| a.to_owned()).collect()
    }

    #[test]
    fn paths_are_made_absolute_and_unknown_options_refused() {
        let cwd = std::env::temp_dir();
        let at = |name: &str| cwd.join(name).display().to_string();
        assert_eq!(
            example_args(&[], &cwd).unwrap(),
            strings(&["--seeds", "42,7", "--report", &at("target/world-report")])
        );
        assert_eq!(
            example_args(
                &strings(&[
                    "--against",
                    "old.ron",
                    "--with",
                    "marsh",
                    "--seeds",
                    "1",
                    "--out",
                    "r"
                ]),
                &cwd
            )
            .unwrap(),
            strings(&[
                "--worldgen",
                &at("old.ron"),
                "--with",
                "marsh",
                "--seeds",
                "1",
                "--report",
                &at("r")
            ])
        );
        for bad in [&["old.ron"][..], &["--out"], &["--seed", "1"]] {
            assert!(example_args(&strings(bad), &cwd).is_err(), "{bad:?}");
        }
    }
}
