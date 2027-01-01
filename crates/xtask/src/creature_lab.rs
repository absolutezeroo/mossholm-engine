//! `cargo xtask creature-lab <kind>[=count] ...` (ADR 0097): creatures of the content's packs lived in on a flat
//! field, without the game, and what they did of their days. The lab is `game_server`'s `creature_lab` example
//! (this crate is std only, it cannot load a pack): this runs it with `cargo run --release`, the content's path
//! made absolute first since cargo runs it from the repository root. With `--scene`, what many of them cost.

use std::path::Path;

use crate::content_report::absolute;
use crate::{Result, cargo};

pub const USAGE: &str = "creature-lab <kind>[=count] ... [--days N] [--floor BLOCK] [--content DIR]\n  creatures lived in on a flat field without the game (10 of each kind for 3 of the world's days),\n  several kinds together to see who hunts whom: how long and how often each of their deeds is done,\n  what their gauges come to, the deeds none ever did; --floor: the block of the field\n  creature-lab <kind>=count ... --scene scattered|packed|panic|maze|farm [--seconds N]\n  what so many cost instead, three runs of 60 s: the ticks, how late they decide, how long they wait for a way\n  (panic: groups of 50 and a player who runs into one; maze: all look for a way at once;\n  farm: a crowd that eats what lies at its feet)";

pub fn run(args: &[String]) -> Result<()> {
    let cwd = std::env::current_dir().map_err(|e| format!("current folder: {e}"))?;
    let forwarded = example_args(args, &cwd)?;
    let mut command = vec![
        "run",
        "--quiet",
        "--release",
        "-p",
        "game_server",
        "--example",
        "creature_lab",
        "--",
    ];
    command.extend(forwarded.iter().map(String::as_str));
    cargo(&command)
}

/// The example's arguments: these, the folder after `--content` absolute against `cwd`. The example judges the
/// rest.
fn example_args(args: &[String], cwd: &Path) -> Result<Vec<String>> {
    if args.is_empty() {
        return Err(format!("creature-lab: which creature?\n{USAGE}"));
    }
    let mut forwarded = Vec::with_capacity(args.len());
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        forwarded.push(arg.clone());
        if arg == "--content" {
            let value = args
                .next()
                .ok_or(format!("creature-lab: --content needs a folder\n{USAGE}"))?;
            forwarded.push(absolute(value, cwd));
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
    fn the_content_is_made_absolute_and_the_rest_handed_on() {
        let cwd = std::env::temp_dir();
        let given = strings(&["walker=3", "--content", "content/x", "--days", "2"]);
        let mut expected = given.clone();
        expected[2] = cwd.join("content/x").display().to_string();
        assert_eq!(example_args(&given, &cwd).unwrap(), expected);
        for bad in [&[][..], &["walker", "--content"]] {
            assert!(example_args(&strings(bad), &cwd).is_err(), "{bad:?}");
        }
    }
}
