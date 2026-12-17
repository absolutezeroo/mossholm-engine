//! The content report of a pack folder, off-game (owner's audit V3, D05 and D11): ids,
//! preimage bytes, longest keys and texture layers against their caps, per block type, and
//! what changed since a report written earlier. `cargo xtask content-report` runs it.
//!
//! ```text
//! cargo run -p game_content --example content_report -- --out old.ron
//! (edit the pack)
//! cargo run -p game_content --example content_report -- --against old.ron
//! ```
//!
//! An example rather than a binary: `game_content` does no I/O (its `AGENTS.md`), and an
//! example is the crate's own command-line tool without being part of the library, as
//! `game_worldgen`'s `worldmap`. The folder is read as the server and the client read it:
//! every entry listed by `game_content::folder_listing` (dotfiles left out, sorted).

use std::error::Error;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use game_content::{ContentReport, compare_reports, folder_listing, render_changes};

const USAGE: &str = "\
content_report: the content report of a pack (ids, preimage bytes, longest keys, texture
layers, per block type), and what changed since an earlier report.

  --pack DIR      pack folder with pack.ron, blocks/ and assets/
                  (default the repo's content/mossholm; only the base pack loads for now)
  --out FILE      also write the report as RON, for a later --against
  --against FILE  a report written with --out: list what changed since, risks first marked";

fn main() -> Result<(), Box<dyn Error>> {
    let mut pack = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/mossholm"
    ));
    let (mut out, mut against) = (None, None);
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        if flag == "--help" || flag == "-h" {
            eprintln!("{USAGE}");
            return Ok(());
        }
        let value = args
            .next()
            .ok_or(format!("{flag} needs a value\n\n{USAGE}"))?;
        match flag.as_str() {
            "--pack" => pack = PathBuf::from(value),
            "--out" => out = Some(PathBuf::from(value)),
            "--against" => against = Some(PathBuf::from(value)),
            _ => return Err(format!("unknown option {flag}\n\n{USAGE}").into()),
        }
    }

    let pack_dir = pack.display().to_string();
    let registry = game_content::load_core_pack(
        &pack_dir,
        &read(&pack.join("pack.ron"))?,
        &read_folder(&pack.join("blocks"))?,
    )?;
    // Appearances are client files: a pack without `assets/blocks/` reports no layers.
    let assets = pack.join("assets").join("blocks");
    let appearances = if assets.is_dir() {
        let textures: Vec<String> = folder_listing(entries(&pack.join("assets/textures/blocks"))?)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        Some(game_content::load_core_appearances(
            &pack_dir,
            &registry,
            &read_folder(&assets)?,
            &textures,
        )?)
    } else {
        None
    };
    let report = ContentReport::new(&registry, appearances.as_ref());

    let mut text = report.to_text();
    if let Some(path) = &against {
        let old = ContentReport::from_ron(&read(path)?)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        text.push_str(&format!("\nagainst {}\n", path.display()));
        text.push_str(&render_changes(&compare_reports(&old, &report)));
    }
    std::io::stdout().lock().write_all(text.as_bytes())?;
    if let Some(path) = &out {
        std::fs::write(path, report.to_ron()?)
            .map_err(|e| format!("writing {}: {e}", path.display()))?;
        eprintln!("wrote {}", path.display());
    }
    Ok(())
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("reading {}: {e}", path.display()))
}

/// The `(file name, contents)` pairs of a folder, as `game_server::startup` reads `blocks/`.
fn read_folder(dir: &Path) -> Result<Vec<(String, String)>, String> {
    folder_listing(entries(dir)?)
        .into_iter()
        .map(|(name, is_dir)| {
            if is_dir {
                return Ok((name, String::new()));
            }
            Ok((name.clone(), read(&dir.join(&name))?))
        })
        .collect()
}

/// The `(file name, is a folder)` pairs of `dir`, unsorted and unfiltered.
fn entries(dir: &Path) -> Result<Vec<(String, bool)>, String> {
    let listing = |e: std::io::Error| format!("listing {}: {e}", dir.display());
    std::fs::read_dir(dir)
        .map_err(listing)?
        .map(|entry| {
            let entry = entry.map_err(listing)?;
            let name = entry.file_name().to_string_lossy().into_owned();
            Ok((name, entry.path().is_dir()))
        })
        .collect()
}
