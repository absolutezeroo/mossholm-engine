//! `cargo run -p game_server --example loot -- <block[state]> [--by WAY] [--tool ITEM] [--biome NAME]
//! [--table NAME] [--seed N] [--times N] [--pack ID]... [--content DIR]` (what `cargo xtask loot` runs,
//! ADR 0092): how what a block gives when it goes is drawn with the content folder's packs, entry by entry
//! (`game_server::loot_explained`). No world is read nor made.

use std::path::PathBuf;

use anyhow::{Context, anyhow, bail};
use game_content::blocks::PackChoice;
use game_server::loot_explained::{Question, explain};

const USAGE: &str = "usage: <block[state]> [--by WAY] [--tool ITEM] [--biome NAME] [--table NAME] \
                     [--seed N] [--times N] [--pack ID]... [--content DIR]";

#[expect(clippy::print_stdout, reason = "the report is this tool's output")]
fn main() -> anyhow::Result<()> {
    let mut block = None;
    let mut question = Question {
        block: String::new(),
        way: "broken".to_owned(),
        tool: None,
        biome: None,
        table: None,
        seed: 0,
        times: 1,
    };
    let mut choice = PackChoice::default();
    let mut content_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../content");
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if !arg.starts_with("--") {
            if block.replace(arg).is_some() {
                bail!("one block only ({USAGE})");
            }
            continue;
        }
        let value = (args.next()).with_context(|| format!("{arg} needs a value ({USAGE})"))?;
        let number = || format!("{arg} takes a number, not `{value}`");
        match arg.as_str() {
            "--by" => question.way = value,
            "--tool" => question.tool = Some(value),
            "--biome" => question.biome = Some(value),
            "--table" => question.table = Some(value),
            "--seed" => question.seed = value.parse().with_context(number)?,
            "--times" => question.times = value.parse().with_context(number)?,
            "--pack" => {
                choice.add_ons.insert(value);
            }
            "--content" => content_dir = PathBuf::from(value),
            _ => bail!("unknown option `{arg}` ({USAGE})"),
        }
    }
    question.block = block.with_context(|| format!("which block? ({USAGE})"))?;
    let (registry, content) = game_server::load_content(&content_dir, &choice)
        .with_context(|| format!("loading the content in {}", content_dir.display()))?;
    if let Some(absent) = content.packs.absent.first() {
        bail!("no pack `{absent}` in {}", content_dir.display());
    }
    let text = explain(&registry, &content, &question).map_err(|problem| anyhow!(problem))?;
    print!("{text}");
    Ok(())
}
