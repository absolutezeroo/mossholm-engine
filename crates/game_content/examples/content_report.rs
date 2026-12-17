//! The content report of a pack folder, off-game (owner's audit V3, D05, D11 and D12's O01):
//! ids, preimage bytes, longest keys and texture layers against their caps, per block type and
//! per state, and what changed since a report written earlier. `cargo xtask content-report`
//! runs it.
//!
//! ```text
//! cargo run -p game_content --example content_report -- --out old.ron
//! (edit the pack)
//! cargo run -p game_content --example content_report -- --against old.ron
//! ```
//!
//! Besides the report, it runs the checks the server runs at start-up on the same files: the
//! appearances (the pack's strict check), `worldgen.ron` against the pack's registry (as
//! `game_server::startup::load_core_pack`), and the snapshot encoder (`build_snapshot`, as
//! `insert_world_registry`). Errors are printed with their `Display` form (each names its file)
//! and the exit code is non-zero; when the blocks load but a later check fails, the report is
//! still printed (`texture layers: not checked` when the appearances failed), and `--out` is
//! not written.
//!
//! An example rather than a binary: `game_content` does no I/O (its `AGENTS.md`), and an
//! example is the crate's own command-line tool without being part of the library, as
//! `game_worldgen`'s `worldmap`. The folder is read as the server and the client read it:
//! every entry listed by `game_content::folder_listing` (dotfiles left out, sorted).

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use game_content::{
    ContentReport, LoadError, LoadedPack, ResolvedAppearances, compare_reports, folder_listing,
    render_changes,
};

const USAGE: &str = "\
content_report: the content report of a pack (ids, preimage bytes, longest keys, texture
layers, per block type and state), what changed since an earlier report, and the server's
start-up checks (appearances, worldgen.ron, the registry snapshot).

  --pack DIR      pack folder with pack.ron, blocks/, worldgen.ron and assets/
                  (default the repo's content/mossholm; only the base pack loads for now)
  --out FILE      also write the report as RON, for a later --against (only when every
                  check passes)
  --against FILE  a report written with --out: list what changed since, risks first marked";

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        // The report is printed and each failed check is listed on stderr.
        Ok(false) => ExitCode::FAILURE,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

/// One start-up check: what it found (`Ok`, shown after `ok`) or its error, as shown.
struct Check {
    name: &'static str,
    result: Result<String, String>,
}

/// Prints the report and the checks; `Ok(false)` when a check failed, `Err` when there is no
/// report to print (bad arguments, blocks that do not load, an unreadable folder).
fn run() -> Result<bool, String> {
    let mut pack = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/mossholm"
    ));
    let (mut out, mut against) = (None, None);
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        if flag == "--help" || flag == "-h" {
            eprintln!("{USAGE}");
            return Ok(true);
        }
        let value = args
            .next()
            .ok_or(format!("{flag} needs a value\n\n{USAGE}"))?;
        match flag.as_str() {
            "--pack" => pack = PathBuf::from(value),
            "--out" => out = Some(PathBuf::from(value)),
            "--against" => against = Some(PathBuf::from(value)),
            _ => return Err(format!("unknown option {flag}\n\n{USAGE}")),
        }
    }

    let pack_dir = pack.display().to_string();
    // Without blocks there is no registry, so no report: the error alone.
    let loaded = game_content::load_core_pack_with_sources(
        &pack_dir,
        &read(&pack.join("pack.ron"))?,
        &read_folder(&pack.join("blocks"))?,
    )
    .map_err(|e| format!("the blocks do not load, no report: {e}"))?;

    // Appearances are client files: a pack without `assets/blocks/` reports no layers.
    let assets = pack.join("assets").join("blocks");
    let appearances = assets
        .is_dir()
        .then(|| load_appearances(&pack, &pack_dir, &loaded));
    let checks = [
        Check {
            name: "appearances",
            result: match &appearances {
                None => Ok("not checked: no assets/blocks folder".to_owned()),
                Some(Ok(_)) => Ok("ok".to_owned()),
                Some(Err(e)) => Err(e.clone()),
            },
        },
        Check {
            name: "worldgen.ron",
            result: check_worldgen(&pack, &pack_dir, &loaded),
        },
        // The start-up encoder, checked as a client would check its bytes.
        Check {
            name: "snapshot",
            result: game_content::build_snapshot(&loaded.registry)
                .map(|built| {
                    format!(
                        "ok, {} bytes, {} compressed",
                        built.preimage_len,
                        built.compressed.len()
                    )
                })
                .map_err(|e| format!("the registry snapshot does not build: {e}")),
        },
    ];
    // A failed appearance check leaves the layers out: `texture layers: not checked`.
    let report =
        ContentReport::of_pack(&loaded, appearances.as_ref().and_then(|a| a.as_ref().ok()));

    let mut text = report.to_text();
    text.push_str("\nchecks\n");
    for check in &checks {
        let state = match &check.result {
            Ok(found) => found.as_str(),
            Err(_) => "FAILED (below)",
        };
        text.push_str(&format!("  {}: {state}\n", check.name));
    }
    if let Some(path) = &against {
        let old = ContentReport::from_ron(&read(path)?)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        text.push_str(&format!("\nagainst {}\n", path.display()));
        text.push_str(&render_changes(&compare_reports(&old, &report)));
    }
    std::io::stdout()
        .lock()
        .write_all(text.as_bytes())
        .map_err(|e| format!("writing the report: {e}"))?;

    let failed: Vec<&Check> = checks.iter().filter(|c| c.result.is_err()).collect();
    for check in &failed {
        if let Err(e) = &check.result {
            eprintln!("error: {}: {e}", check.name);
        }
    }
    if let Some(path) = &out {
        if failed.is_empty() {
            let ron = report.to_ron().map_err(|e| e.to_string())?;
            std::fs::write(path, ron).map_err(|e| format!("writing {}: {e}", path.display()))?;
            eprintln!("wrote {}", path.display());
        } else {
            eprintln!(
                "not written: {} ({} check(s) failed)",
                path.display(),
                failed.len()
            );
        }
    }
    Ok(failed.is_empty())
}

/// The pack's strict appearance check (`load_core_appearances`), its error as shown.
fn load_appearances(
    pack: &Path,
    pack_dir: &str,
    loaded: &LoadedPack,
) -> Result<ResolvedAppearances, String> {
    let textures: Vec<String> = folder_listing(entries(&pack.join("assets/textures/blocks"))?)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    game_content::load_core_appearances(
        pack_dir,
        &loaded.registry,
        &read_folder(&pack.join("assets").join("blocks"))?,
        &textures,
    )
    .map_err(|e| e.to_string())
}

/// `worldgen.ron` checked against the pack's registry, as the server does at start-up (a
/// missing file is an error there too).
fn check_worldgen(pack: &Path, pack_dir: &str, loaded: &LoadedPack) -> Result<String, String> {
    let text = read(&pack.join("worldgen.ron"))?;
    match game_content::load_worldgen(&text, &loaded.registry) {
        Ok(_) => Ok("ok".to_owned()),
        // Its `Display` is `worldgen.ron:line:col: ...`: the folder in front names the file.
        Err(e @ LoadError::Worldgen(_)) => Err(format!("{pack_dir}/{e}")),
        Err(e) => Err(format!("{pack_dir}/worldgen.ron: {e}")),
    }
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
