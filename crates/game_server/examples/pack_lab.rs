//! `cargo run -p game_server --example pack_lab -- [pack id] [--content DIR] [--out DIR]` (what `cargo xtask qa content`
//! runs, `docs/specs/playtesting.md`, "The pack lab"): each thing the item files of a pack promise, played on the
//! server's own rules, and what nobody checked (`game_server::pack_checks`). Without a pack, the game's. `--out` keeps
//! all of it in `<pack>.json` too. It fails when something does not do what its file says, never for a hole. No world is
//! read nor made, and no script runs.

use std::path::PathBuf;

use anyhow::{Context, bail};
use game_content::blocks::PackChoice;
use game_server::pack_checks::{PackLab, run_pack_lab};

const USAGE: &str = "usage: [pack id] [--content DIR] [--out DIR]";

#[expect(clippy::print_stdout, reason = "the report is this tool's output")]
fn main() -> anyhow::Result<()> {
    let (mut pack, mut out) = (None, None);
    let mut content_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../content");
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if !arg.starts_with("--") {
            if pack.replace(arg).is_some() {
                bail!("one pack only ({USAGE})");
            }
            continue;
        }
        let value = (args.next()).with_context(|| format!("{arg} needs a value ({USAGE})"))?;
        match arg.as_str() {
            "--content" => content_dir = PathBuf::from(value),
            "--out" => out = Some(PathBuf::from(value)),
            _ => bail!("unknown option `{arg}` ({USAGE})"),
        }
    }
    // The game's own pack may be named as an add-on: it is there already.
    let choice = PackChoice {
        add_ons: pack.iter().cloned().collect(),
        ..PackChoice::default()
    };
    let (registry, content) = game_server::load_content(&content_dir, &choice)
        .with_context(|| format!("loading the content in {}", content_dir.display()))?;
    if let Some(absent) = content.packs.absent.first() {
        bail!("no pack `{absent}` in {}", content_dir.display());
    }
    let lab = PackLab { pack, content_dir };
    let ledger = run_pack_lab(&registry, &content, &lab)?;
    let pack = lab.pack.as_ref().unwrap_or(&content.pack);
    print!("{pack}, its items:\n{}", ledger.to_text());
    if let Some(out) = out {
        let path = out.join(format!("{pack}.json"));
        let text = serde_json::to_string_pretty(&ledger.to_json())?;
        std::fs::create_dir_all(&out).with_context(|| format!("making {}", out.display()))?;
        std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))?;
        println!("wrote {}", path.display());
    }
    if ledger.failed() {
        bail!("something of `{pack}` does not do what its file says: see FAILED above");
    }
    Ok(())
}
