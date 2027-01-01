//! `cargo run -p game_server --example loot -- <block[state]> [--by WAY] [--tool ITEM] [--biome NAME]
//! [--table NAME] [--seed N] [--times N] [--pack ID]... [--content DIR]` (what `cargo xtask loot` runs,
//! ADR 0092): how what a block gives when it goes is drawn with the content folder's packs, entry by entry
//! (`game_server::loot_explained`). Without a block, `--yields FILE` writes what every block and table gives on
//! average, and `--against FILE` tells what changed since such a file was written. No world is read nor made.

use std::path::PathBuf;

use anyhow::{Context, anyhow, bail};
use game_content::blocks::PackChoice;
use game_server::loot_explained::{Question, Yields, changes, explain, yields_of};

const USAGE: &str = "usage: <block[state]> [--by WAY] [--tool ITEM] [--biome NAME] [--table NAME] \
                     [--seed N] [--times N] [--pack ID]... [--content DIR], or [--yields FILE] \
                     [--against FILE] [--pack ID]... [--content DIR]";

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
    let (mut written, mut against) = (None, None);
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
            "--yields" => written = Some(PathBuf::from(value)),
            "--against" => against = Some(PathBuf::from(value)),
            "--pack" => {
                choice.add_ons.insert(value);
            }
            "--content" => content_dir = PathBuf::from(value),
            _ => bail!("unknown option `{arg}` ({USAGE})"),
        }
    }
    let of_all = written.is_some() || against.is_some();
    match block {
        Some(_) if of_all => bail!("a block, or every one of them ({USAGE})"),
        Some(block) => question.block = block,
        None if of_all => {}
        None => bail!("which block? ({USAGE})"),
    }
    let (registry, content) = game_server::load_content(&content_dir, &choice)
        .with_context(|| format!("loading the content in {}", content_dir.display()))?;
    if let Some(absent) = content.packs.absent.first() {
        bail!("no pack `{absent}` in {}", content_dir.display());
    }
    if !of_all {
        let text = explain(&registry, &content, &question).map_err(|problem| anyhow!(problem))?;
        print!("{text}");
        return Ok(());
    }
    // Read before anything is written: both may name one file.
    let old = against.map(|path| {
        let text = std::fs::read_to_string(&path).map_err(|error| error.to_string());
        let old = text.and_then(|text| Yields::from_ron(&text));
        old.map_err(|problem| anyhow!("{}: {problem}", path.display()))
    });
    let old = old.transpose()?;
    let yields = yields_of(&registry, &content);
    if let Some(old) = old {
        print!("{}", changes(&old, &yields));
    }
    if let Some(path) = written {
        let text = yields.to_ron().map_err(|problem| anyhow!(problem))?;
        std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))?;
        println!("wrote {}", path.display());
    }
    Ok(())
}
