//! `cargo xtask qa`: what the playtest cases left in `target/qa` (`docs/specs/playtesting.md`). `qa issues` groups
//! the runs kept by how they ended; `qa replay` plays one of them again and says how often it ends the same way.
//! `qa content` plays what the files of a pack promise, and lists what nobody checked.

mod content;
mod issues;
mod kept;
mod replay;

use std::path::Path;

use crate::{Result, workspace_root};
use replay::Options;

pub const USAGE: &str = "qa issues | qa replay <run folder> [--times N] [--migrated] | qa content [pack] [--content DIR]
  issues    the playtest runs that did not pass (target/qa/runs/), grouped by what went wrong: how many, the first
            and the last, at which commits
  replay    plays the case of a run again (default 3 times): how often it ends the same way, and the first thing
            that went differently for each player. Refuses to compare once the content or the protocol changed,
            unless --migrated. What it found is added to the folder's replays.jsonl
  content   what the item files of a pack promise (the game's pack by default), played on the server's own rules
            without a world: stacks, tools, wear, what is consumed; and what nobody checked. Fails when something
            does not do what its file says, never for a hole. All of it in target/qa/content/<pack>.json";

pub fn run(args: &[String]) -> Result<()> {
    let root = workspace_root().join("target/qa");
    match args.split_first() {
        Some((command, [])) if command == "issues" => issues::run(&root),
        Some((command, rest)) if command == "replay" => {
            let options = Options::parse(rest)?;
            replay::run(&root, &options)
        }
        Some((command, rest)) if command == "content" => content::run(&root, rest),
        _ => Err(format!(
            "qa: issues, replay and a run folder, or content\n{USAGE}"
        )),
    }
}

/// `folder` as the commands show it: its name alone when it lies where runs are kept.
fn shown(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or(folder.as_os_str());
    name.to_string_lossy().into_owned()
}
