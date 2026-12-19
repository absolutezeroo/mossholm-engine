//! `cargo run -p game_server --example world_check -- <world dir> [--content DIR]` (what
//! `cargo xtask world-check` runs, ADR 0037): what a world needs before it opens with the
//! content folder's packs (the server's `content_dir`; default: the repository's `content/`),
//! without opening it. Prints the report
//! (`game_server::missing_content::WorldCheck::to_text`) and exits non-zero when the world
//! needs an action, or when it cannot be checked (another process holds it, a damaged file).
//! Never writes to the world.

use std::path::PathBuf;

use anyhow::{Context, bail};

#[expect(clippy::print_stdout, reason = "the report is this tool's output")]
fn main() -> anyhow::Result<()> {
    let mut world = None;
    let mut content_dir = None;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--content" {
            content_dir = Some(PathBuf::from(
                args.next().context("--content needs a folder")?,
            ));
        } else if world.is_none() {
            world = Some(PathBuf::from(arg));
        } else {
            bail!("one world folder only (usage: <world dir> [--content DIR])");
        }
    }
    let world = world.context("which world? (usage: <world dir> [--content DIR])")?;
    let content_dir = content_dir
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../content"));
    let (content, _worldgen) = game_server::load_core_pack(&content_dir)
        .with_context(|| format!("loading the content in {}", content_dir.display()))?;
    let check = game_server::missing_content::check_world(&world, &content)
        .with_context(|| format!("checking {}", world.display()))?;
    print!("{}", check.to_text());
    if check.needs_action() {
        bail!("{}: action needed", world.display());
    }
    Ok(())
}
