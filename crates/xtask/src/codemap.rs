//! `cargo xtask codemap [--check]`: a map of the code, generated from the sources so that it
//! cannot drift. It writes `docs/CODEMAP.md` (committed: where each thing lives and what
//! depends on what, for agents and humans) and `target/codemap/index.html` (an interactive
//! graph, not committed). `--check` fails if the committed Markdown is out of date.
//!
//! A text scan, not a compiler: see [`source`] for what it reads and [`model`] for how paths
//! are resolved. Good enough to find one's way; the IDE answers precise questions.

mod html;
mod markdown;
mod model;
pub(crate) mod source;

pub(crate) use model::{CodeMap, Module};

use std::fs;
use std::path::Path;

use crate::json::Json;
use crate::{Result, output, workspace_root};

/// The committed map, relative to the workspace root.
const MARKDOWN: &str = "docs/CODEMAP.md";
/// The interactive view, relative to the workspace root (under `target/`: never committed).
const HTML: &str = "target/codemap/index.html";

/// The map of the sources as they are now.
pub(crate) fn read() -> Result<CodeMap> {
    let root = workspace_root();
    of(&metadata(&root)?, &root)
}

/// What cargo says of the workspace in `root`: this one, or another revision of it.
pub(crate) fn metadata(root: &Path) -> Result<Json> {
    let manifest = root.join("Cargo.toml");
    let manifest = manifest.to_string_lossy();
    let told = output(
        "cargo",
        &[
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--manifest-path",
            &manifest,
        ],
    )?;
    Json::parse(&told).map_err(|e| format!("cargo metadata: {e}"))
}

/// The map of the workspace in `root`, of which cargo says `metadata`.
pub(crate) fn of(metadata: &Json, root: &Path) -> Result<CodeMap> {
    model::build(metadata, root)
}

pub fn run(check: bool) -> Result<()> {
    let root = workspace_root();
    let map = read()?;
    let markdown = markdown::render(&map);
    let path = root.join(MARKDOWN);
    if check {
        let committed =
            fs::read_to_string(&path).map_err(|e| format!("reading {MARKDOWN}: {e}"))?;
        // A checkout may have turned LF into CRLF.
        if committed.replace("\r\n", "\n") != markdown {
            return Err(format!(
                "{MARKDOWN} is out of date: run `cargo xtask codemap` and commit it"
            ));
        }
        println!("xtask: {MARKDOWN} is up to date");
        return Ok(());
    }
    fs::write(&path, markdown).map_err(|e| format!("writing {MARKDOWN}: {e}"))?;
    let html = root.join(HTML);
    if let Some(dir) = html.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
    }
    fs::write(&html, html::render(&map)).map_err(|e| format!("writing {HTML}: {e}"))?;
    println!(
        "xtask: {} crates, {} modules, {} links between modules\n  wrote {MARKDOWN}\n  wrote {HTML} \
         (open it in a browser)",
        map.crates.len(),
        map.modules.len(),
        map.edges.len()
    );
    Ok(())
}
