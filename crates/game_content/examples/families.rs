//! `cargo xtask families [--check]`: expands the pack's family files
//! (`<pack>/families/*.ron`, `game_content::families::expand`) into ordinary block and appearance files,
//! then loads the pack as the server does (blocks, strict appearances, `worldgen.ron`, snapshot),
//! after checking that each material is a block of the pack or of one it depends on. `--check`
//! writes nothing and fails when a generated file is missing or differs, when a hand-written
//! file sits where a member goes, or when a generated file is no longer produced (an orphan).
//! Orphans are never deleted: the tool names them, a person removes them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use game_content::{
    families::{GENERATED_MARKER, GeneratedFile},
    listing::folder_listing,
    pack::PackManifest,
};

#[path = "support/pack_files.rs"]
mod pack_files;

use pack_files::{entries, load_appearances, load_content, read, read_content, read_folder};

const USAGE: &str = "\
families: writes the block and appearance files of the pack's families (families/*.ron), or
checks them (--check), then loads the pack as the server does.

  --pack DIR  pack folder (default the repo's content/mossholm_survival)
  --check     write nothing; fail if a generated file is missing, differs, is orphaned, or a
              hand-written file sits where a member goes";

/// The folders a family writes into, inside the pack.
const OUTPUT_FOLDERS: [&str; 2] = ["blocks", "assets/blocks"];

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(problems) => {
            for problem in problems {
                eprintln!("error: {problem}");
            }
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Vec<String>> {
    let mut pack = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/mossholm_survival"
    ));
    let mut check = false;
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--help" | "-h" => {
                eprintln!("{USAGE}");
                return Ok(());
            }
            "--check" => check = true,
            "--pack" => {
                pack = PathBuf::from(
                    args.next()
                        .ok_or_else(|| vec![format!("--pack needs a folder\n\n{USAGE}")])?,
                );
            }
            other => return Err(vec![format!("unknown option {other}\n\n{USAGE}")]),
        }
    }
    let one = |e: String| vec![e];
    let manifest = game_content::pack::parse_manifest(&read(&pack.join("pack.ron")).map_err(one)?)
        .map_err(|e| vec![format!("{}/pack.ron: {e}", pack.display())])?;
    let expected = expected_files(&pack, &manifest.id)?;
    let missing = missing_bases(&pack, &manifest).map_err(one)?;
    if !missing.is_empty() {
        return Err(missing);
    }
    let present = generated_and_hand_written(&pack).map_err(one)?;

    let mut problems = Vec::new();
    let mut written = 0;
    for (path, text) in &expected {
        match present.get(path) {
            Some(Existing::HandWritten) => problems.push(format!(
                "{path} is written by hand but the families generate it: remove the member \
                 from its family or the file from the pack"
            )),
            Some(Existing::Generated(current)) if current == text => {}
            found => {
                if check {
                    let state = if found.is_some() {
                        "differs"
                    } else {
                        "is missing"
                    };
                    problems.push(format!(
                        "{path} {state}: run `cargo xtask families` and commit the result"
                    ));
                } else {
                    let target = pack.join(path);
                    std::fs::write(&target, text)
                        .map_err(|e| vec![format!("writing {}: {e}", target.display())])?;
                    written += 1;
                }
            }
        }
    }
    for (path, existing) in &present {
        if matches!(existing, Existing::Generated(_)) && !expected.contains_key(path) {
            problems.push(format!(
                "{path} was generated but no family produces it any more: delete it (never \
                 done by the tool), or remove its generated first line if it is written by hand"
            ));
        }
    }
    if !check {
        eprintln!(
            "families: {} files expected, {written} written",
            expected.len()
        );
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    validate(&pack).map_err(one)?;
    eprintln!("families: ok, the pack loads");
    Ok(())
}

/// Every file the pack's family files produce, by path inside the pack; a path two families
/// produce is an error.
fn expected_files(pack: &Path, pack_id: &str) -> Result<BTreeMap<String, String>, Vec<String>> {
    let folder = pack.join("families");
    if !folder.is_dir() {
        return Ok(BTreeMap::new());
    }
    let mut expected = BTreeMap::new();
    let mut problems = Vec::new();
    for (name, is_dir) in folder_listing(entries(&folder).map_err(|e| vec![e])?) {
        let source = format!("families/{name}");
        if is_dir || !name.ends_with(".ron") {
            problems.push(format!("{source}: a family is a `.ron` file"));
            continue;
        }
        let text = read(&folder.join(&name)).map_err(|e| vec![e])?;
        let family = match game_content::families::parse_family(&text) {
            Ok(family) => family,
            Err(e) => {
                problems.push(format!("{}/{source}:{e}", pack.display()));
                continue;
            }
        };
        match game_content::families::expand(&family, pack_id, &source) {
            Ok(files) => {
                for GeneratedFile { path, text } in files {
                    if expected.insert(path.clone(), text).is_some() {
                        problems.push(format!("{path} is produced by two families"));
                    }
                }
            }
            Err(errors) => problems.extend(
                errors
                    .into_iter()
                    .map(|e| format!("{}/{source}: {e}", pack.display())),
            ),
        }
    }
    if problems.is_empty() {
        Ok(expected)
    } else {
        Err(problems)
    }
}

/// Each family's materials that are no block of the pack nor of one it depends on
/// (`game_content::families::materials_without_block`).
fn missing_bases(pack: &Path, manifest: &PackManifest) -> Result<Vec<String>, String> {
    let folder = pack.join("families");
    let mut missing = Vec::new();
    if !folder.is_dir() {
        return Ok(missing);
    }
    let block_file = |id: &str, name: &str| {
        let owner = if id == manifest.id {
            pack.to_owned()
        } else {
            // The packs lie side by side in the content folder, each named by its id.
            pack.with_file_name(id)
        };
        owner.join("blocks").join(format!("{name}.ron")).is_file()
    };
    for (name, is_dir) in folder_listing(entries(&folder)?) {
        if is_dir || !name.ends_with(".ron") {
            continue;
        }
        // Already parsed by `expected_files`: an error there stopped before this.
        let Ok(family) = game_content::families::parse_family(&read(&folder.join(&name))?) else {
            continue;
        };
        for material in
            game_content::families::materials_without_block(&family, manifest, block_file)
        {
            missing.push(format!(
                "families/{name}: material `{material}` is no block of the pack nor of a pack it \
                 depends on (blocks/{material}.ron)"
            ));
        }
    }
    Ok(missing)
}

enum Existing {
    Generated(String),
    HandWritten,
}

/// The `.ron` files of the output folders, by path inside the pack: generated (their first
/// line is [`GENERATED_MARKER`]'s) or written by hand.
fn generated_and_hand_written(pack: &Path) -> Result<BTreeMap<String, Existing>, String> {
    let mut found = BTreeMap::new();
    for folder in OUTPUT_FOLDERS {
        let dir = pack.join(folder);
        if !dir.is_dir() {
            continue;
        }
        for (name, text) in read_folder(&dir)? {
            if !name.ends_with(".ron") {
                continue;
            }
            let existing = if text.starts_with(GENERATED_MARKER) {
                Existing::Generated(text)
            } else {
                Existing::HandWritten
            };
            found.insert(format!("{folder}/{name}"), existing);
        }
    }
    Ok(found)
}

/// The pack's content folder (its parent) as the server loads it: every pack's blocks, their
/// appearances (strict), this pack's `worldgen.ron` if it has one, and the snapshot.
fn validate(pack: &Path) -> Result<(), String> {
    let pack_dir = pack.display().to_string();
    let content = pack
        .parent()
        .ok_or_else(|| format!("{pack_dir}: a pack lives in a content folder"))?;
    let packs = read_content(content)?;
    let loaded = load_content(&packs).map_err(|e| format!("the blocks do not load: {e}"))?;
    load_appearances(&packs, &loaded)?;
    let worldgen = pack.join("world/worldgen.ron");
    if worldgen.is_file() {
        game_content::worldgen::load_worldgen(&read(&worldgen)?, &loaded.registry)
            .map_err(|e| format!("{pack_dir}/world/worldgen.ron: {e}"))?;
    }
    game_content::snapshot::build_snapshot(
        &loaded.registry,
        &loaded.items,
        &loaded.bodies,
        &loaded.screens,
        &loaded.skies,
        &loaded.gauges.table(),
        &Default::default(),
        &loaded.modes,
    )
    .map_err(|e| format!("the registry snapshot does not build: {e}"))?;
    Ok(())
}
