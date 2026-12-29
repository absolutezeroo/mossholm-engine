//! `cargo xtask qa`: what the playtest cases left in `target/qa` (`docs/specs/playtesting.md`). `qa issues` groups
//! the runs kept by how they ended; `qa replay` plays one of them again and says how often it ends the same way.

mod issues;
mod kept;
mod replay;

use std::path::Path;

use crate::{Result, workspace_root};
use replay::Options;

pub const USAGE: &str = "qa issues | qa replay <run folder> [--times N] [--migrated]
  issues    the playtest runs that did not pass (target/qa/runs/), grouped by what went wrong: how many, the first
            and the last, at which commits
  replay    plays the case of a run again (default 3 times): how often it ends the same way, and the first thing
            that went differently for each player. Refuses to compare once the content or the protocol changed,
            unless --migrated. What it found is added to the folder's replays.jsonl";

pub fn run(args: &[String]) -> Result<()> {
    let root = workspace_root().join("target/qa");
    match args.split_first() {
        Some((command, [])) if command == "issues" => issues::run(&root),
        Some((command, rest)) if command == "replay" => {
            let options = Options::parse(rest)?;
            replay::run(&root, &options)
        }
        _ => Err(format!("qa: issues, or replay and a run folder\n{USAGE}")),
    }
}

/// `folder` as the commands show it: its name alone when it lies where runs are kept.
fn shown(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or(folder.as_os_str());
    name.to_string_lossy().into_owned()
}
