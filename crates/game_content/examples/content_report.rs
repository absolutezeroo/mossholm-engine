//! The content report of a content folder (a game of it with every pack made for it, loaded
//! together), off-game (D11 and D12's O01):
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
//! rules that only the whole content can be judged for (`game_content::pack_rules::settle`, which the
//! server calls too), the appearances (the packs' strict check), the game pack's `worldgen.ron` against the registry (as
//! `game_server::startup::load_content`), its player character (as `load_player_looks`), and the
//! snapshot encoder (`build_snapshot`, as `insert_world_registry`). A rule the server refuses a
//! pack for lives in `game_content`, never in the server alone, or the report passes what the
//! server refuses. Errors are printed with their `Display` form (each names its file)
//! and the exit code is non-zero; when the blocks load but a later check fails, the report is
//! still printed (`texture layers: not checked` when the appearances failed), and `--out` is
//! not written.
//!
//! Then the warnings: the components that do nothing on their block, each with its file and line
//! (`game_content::blocks::idle_components`), the family files whose blocks are not written
//! (`game_content::families::unwritten_members`), the recipes that one grid fits
//! (`RecipeTable::rival_notes`), those that give back more than they take
//! (`RecipeTable::gain_notes`), the statuses that end themselves (`PackStatuses::swing_notes`), the sounds and effects that warn of less than what they replace
//! (`Sounds::notes`, `Particles::notes`), and what the language files miss or hold for nothing
//! (`game_content::lang::language_notes`, ADR 0073). They never fail a check: the server takes such a
//! pack.
//!
//! An example rather than a binary: `game_content` does no I/O (its `AGENTS.md`), and an
//! example is the crate's own command-line tool without being part of the library, as
//! `game_worldgen`'s `worldmap`. The folder is read as the server and the client read it:
//! every entry listed by `game_content::listing::folder_listing` (dotfiles left out, sorted).

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use game_content::harms::PackHarms;
use game_content::{
    ContentError, LoadError,
    animations::AnimationPack,
    blocks::{LoadedPacks, PackChoice},
    creature_looks::CreatureLookPack,
    creatures::CreatureSource,
    critters::{CritterKinds, CritterPack},
    emotes::{EmoteSource, PackEmotes},
    item_looks::{ItemDrawn, ItemLookPack},
    items::ItemTags,
    lang::{LanguageSource, Languages, PackLanguage},
    pack::PackManifest,
    pack_rules::{NotSettled, PackRules, Settled, settle},
    particles::{ParticlePack, Particles},
    recipes::RecipeTable,
    report::{ContentReport, Making, compare_reports, land_blocks, render_changes},
    screens::{Screen, ScreenPack},
    skies::{
        SkyPack,
        looks::{IMAGES, image_problem},
    },
    skins::{SkinsDef, WardrobePack},
    sounds::{SoundPack, Sounds},
    statuses::PackStatuses,
};

#[path = "support/pack_files.rs"]
mod pack_files;

use pack_files::{
    PackFolder, load_appearances, load_content, read, read_content, read_folder, sources,
};

const USAGE: &str = "\
content_report: the content report of a game and of the packs made for it (ids, preimage bytes, longest keys, texture
layers, per block type and state), what changed since an earlier report, and the server's
start-up checks (appearances, worldgen.ron, the player character and what it plays, its items in the hand, the screens, the looks of the skies, the registry snapshot,
the packs' options and languages), then warnings: the components that do nothing on their block, the
families whose blocks are not written, the recipes that one grid fits or that
give back more than they take, the statuses that end themselves, the sounds without their words, the warnings that
another pack weakens, and what the language files miss or hold for nothing.

  --content DIR   content folder: the game and every pack made for it are loaded together, as in
                  a world that chose them all (default the repo's content/)
  --game ID       the game pack to report on, needed when the folder holds several
  --out FILE      also write the report as RON, for a later --against (only when every
                  check passes)
  --against FILE  a report written with --out: list what changed since, risks first marked";

fn main() -> ExitCode {
    match run(std::env::args().skip(1)) {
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
fn run(mut args: impl Iterator<Item = String>) -> Result<bool, String> {
    let mut content = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
    let (mut out, mut against, mut game) = (None, None, None);
    while let Some(flag) = args.next() {
        if flag == "--help" || flag == "-h" {
            eprintln!("{USAGE}");
            return Ok(true);
        }
        let value = args
            .next()
            .ok_or(format!("{flag} needs a value\n\n{USAGE}"))?;
        match flag.as_str() {
            "--content" => content = PathBuf::from(value),
            "--game" => game = Some(value),
            "--out" => out = Some(PathBuf::from(value)),
            "--against" => against = Some(PathBuf::from(value)),
            _ => return Err(format!("unknown option {flag}\n\n{USAGE}")),
        }
    }

    let packs = chosen_packs(read_content(&content)?, game)?;
    // Without blocks there is no registry, so no report: the error alone.
    let mut loaded =
        load_content(&packs).map_err(|e| format!("the blocks do not load, no report: {e}"))?;

    // As a server puts it all together, apart from the checks below, which each say all they find.
    let settled = settle_as_a_server(&packs, loaded.clone())?;

    // Before anything reads the screens: they show these.
    let worn_slots = settle_worn_slots(&packs, &mut loaded);
    // Before the statuses and the recipes, which name them.
    let improvements = settle_improved(&packs, &mut loaded);
    let character = read_character(&content, &packs, &loaded);

    // Appearances are client files: every pack's, checked together.
    let appearances = load_appearances(&packs, &loaded);
    let screens = load_screens(&packs, &loaded);
    // The texts the packs' data name, to find in their language files.
    let mut texts: BTreeSet<String> = screens
        .iter()
        .flat_map(BTreeMap::values)
        .flat_map(Screen::text_keys)
        .map(str::to_owned)
        .collect();
    for (id, screen) in screens.iter().flatten() {
        texts.extend(screen.input_keys(id));
    }
    let options = check_options(&packs, &mut texts);
    let mut languages = Vec::new();
    let (sounds, particles) = (
        read_sounds(&packs, &loaded),
        read_particles(&packs, &loaded),
    );
    let emotes = read_emotes(&packs, &loaded);
    let statuses = read_statuses(&packs, &loaded);
    let recipes = (improvements.as_ref())
        .map_err(|_| "not read: an improvement is wrong".to_owned())
        .and_then(|_| read_recipes(&packs, &loaded));
    let making = read_making(&content, &packs, &loaded, recipes.as_ref().ok());
    let mut checks = vec![
        Check {
            name: "harms",
            result: check_harms(&packs, &loaded)
                .map(|harms| format!("ok, {} of them", harms.iter().len())),
        },
        Check {
            name: "slots to wear in",
            result: worn_slots,
        },
        Check {
            name: "improvements",
            result: improvements,
        },
        Check {
            name: "statuses",
            result: (statuses.as_ref())
                .map(|statuses| format!("ok, {} of them", statuses.iter().len()))
                .map_err(Clone::clone),
        },
        Check {
            name: "structures",
            result: check_structures(&packs, &loaded),
        },
        Check {
            name: "realms",
            // Why they are refused is said with what a server refuses to start for.
            result: Ok(settled.as_ref().map_or_else(
                |_| "not read: the packs are refused before".to_owned(),
                |settled| format!("ok, {} of them", settled.realms.iter().len()),
            )),
        },
        Check {
            name: "loot",
            result: check_loot(&packs, &loaded),
        },
        Check {
            name: "items that hold stacks",
            result: check_holders(&packs, &loaded),
        },
        Check {
            name: "recipes",
            result: (recipes.as_ref())
                .map(|recipes| told_of_recipes(recipes, &loaded))
                .map_err(Clone::clone),
        },
        Check {
            name: "what can be had",
            result: Ok(making.as_ref().map_or_else(
                || "not worked out: the recipes, the loot or the land are wrong".to_owned(),
                told_of_making,
            )),
        },
        Check {
            name: "appearances",
            result: appearances
                .as_ref()
                .map(|_| "ok".to_owned())
                .map_err(Clone::clone),
        },
        Check {
            name: "worldgen.ron",
            result: check_worldgen(&content, &loaded, settled.as_ref().ok()),
        },
        Check {
            name: "player character",
            result: (character.as_ref())
                .map_err(Clone::clone)
                .map(|read| match read {
                    None => "ok, none named".to_owned(),
                    Some((_, 0)) => "ok".to_owned(),
                    Some((_, added)) => format!("ok, {added} layers added to it by packs"),
                }),
        },
        Check {
            name: "animations",
            result: check_animations(&packs, &loaded, emotes.as_ref().ok()),
        },
        Check {
            name: "emotes",
            result: (emotes.as_ref())
                .map(|emotes| format!("ok, {}", emotes.iter().len()))
                .map_err(Clone::clone),
        },
        Check {
            name: "creatures",
            result: check_creatures(&packs, &loaded),
        },
        Check {
            name: "items in the hand",
            result: check_items_in_hand(
                &packs,
                &loaded,
                character.as_ref().ok().and_then(Option::as_ref),
            ),
        },
        Check {
            name: "screens",
            result: screens
                .as_ref()
                .map(|screens| format!("ok, {}", screens.len()))
                .map_err(Clone::clone),
        },
        Check {
            name: "looks of the skies",
            result: check_sky_looks(&packs, &loaded),
        },
        Check {
            name: "sounds",
            result: (sounds.as_ref())
                .map(|sounds| format!("ok, {} of them", sounds.sounds.len()))
                .map_err(Clone::clone),
        },
        Check {
            name: "particles",
            result: (particles.as_ref())
                .map(|particles| format!("ok, {} effects", particles.effects.len()))
                .map_err(Clone::clone),
        },
        Check {
            name: "options",
            result: options,
        },
        Check {
            name: "languages",
            result: read_languages(&packs, &mut languages),
        },
        // This crate knows no simulation: a server's start is what makes each body.
        Check {
            name: "bodies",
            result: Ok(format!(
                "{} read, {} of them as packs change them; whether each can move is told when a server starts",
                loaded.bodies.iter().len(),
                loaded.body_changes.len()
            )),
        },
        Check {
            name: "gauges",
            result: Ok(format!(
                "{} read, {} of them as packs change them",
                loaded.gauges.iter().len(),
                loaded.gauge_changes.len()
            )),
        },
        Check {
            name: "items changed",
            result: Ok(format!(
                "{} of them as packs change them",
                loaded.item_changes.len()
            )),
        },
        // The start-up encoder, checked as a client would check its bytes.
        Check {
            name: "snapshot",
            result: game_content::snapshot::build_snapshot(
                &loaded.registry,
                &loaded.items,
                &loaded.bodies,
                &loaded.screens,
                &loaded.skies,
                &loaded.gauges.table(),
                recipes.as_ref().unwrap_or(&RecipeTable::default()),
                &loaded.modes,
            )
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
    let start = match &settled {
        Ok(_) => Ok("ok".to_owned()),
        Err(refused) => {
            let why = refused.error.to_string();
            let said = |check: &Check| check.result.as_ref().err() == Some(&why);
            Err(if checks.iter().any(said) {
                format!("{refused}: as said above")
            } else {
                format!("{refused}: {why}")
            })
        }
    };
    checks.push(Check {
        name: "a server's start",
        result: start,
    });
    // A failed appearance check leaves the layers out: `texture layers: not checked`.
    let mut report = ContentReport::of_packs(&loaded, appearances.as_ref().ok());
    if let Ok(recipes) = &recipes {
        report.add_recipes(recipes);
    }
    report.making = making.unwrap_or_default();

    let mut text = report.to_text();
    text.push_str("\nchecks\n");
    for check in &checks {
        let state = match &check.result {
            Ok(found) => found.as_str(),
            Err(_) => "FAILED (below)",
        };
        text.push_str(&format!("  {}: {state}\n", check.name));
    }
    let idle = game_content::blocks::idle_components(&sources(&packs), &loaded.registry);
    let unwritten = unwritten_families(&packs)?;
    let mut warnings: Vec<String> = idle.iter().map(ToString::to_string).collect();
    warnings.extend(unwritten);
    if let Ok(recipes) = &recipes {
        warnings.extend(recipes.rival_notes(&loaded.items));
        let burning = recipes.burning_kinds(&loaded.screens, loaded.rules.works.values());
        warnings.extend(recipes.gain_notes(&loaded.items, &burning));
    }
    if let (Ok(statuses), Ok(harms)) = (&statuses, check_harms(&packs, &loaded)) {
        warnings.extend(statuses.swing_notes(&loaded.gauges, &harms));
    }
    if let Ok(sounds) = &sounds {
        warnings.extend(sounds.notes(&Languages::merge(&languages)));
    }
    if let Ok(particles) = &particles {
        warnings.extend(particles.notes());
    }
    warnings.extend(game_content::lang::language_notes(&languages, &texts));
    if warnings.is_empty() {
        text.push_str("\nwarnings: none\n");
    } else {
        text.push_str("\nwarnings\n");
        for warning in &warnings {
            text.push_str(&format!("  {warning}\n"));
        }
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

/// What a server makes of the packs once they are loaded, or why it refuses them
/// ([`game_content::pack_rules::settle`]).
fn settle_as_a_server(
    packs: &[PackFolder],
    mut loaded: LoadedPacks,
) -> Result<Result<Settled, NotSettled>, String> {
    let rules = (packs.iter())
        .map(|pack| {
            PackRules::read(&pack.id, &pack.texts.dir, |folder| {
                let dir = pack.path.join(folder);
                if dir.is_dir() {
                    read_folder(&dir)
                } else {
                    Ok(Vec::new())
                }
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(settle(&mut loaded, &rules))
}

/// The packs' family files whose blocks are not written (`game_content::families::unwritten_members`).
fn unwritten_families(packs: &[PackFolder]) -> Result<Vec<String>, String> {
    let mut found = Vec::new();
    for pack in packs {
        let folder = pack.path.join("families");
        if !folder.is_dir() {
            continue;
        }
        for (name, text) in read_folder(&folder)? {
            let source = format!("families/{name}");
            let told = game_content::families::unwritten_members(
                &text,
                &pack.id,
                &source,
                &pack.texts.blocks,
            );
            found.extend(told.map(|told| format!("{}/{told}", pack.texts.dir)));
        }
    }
    Ok(found)
}

/// The packs of the folder the report is about: the game `asked` (else the only one) and every
/// pack made for it, all as a world can choose them; the others are named. A folder without a game
/// is taken whole: its report says what it lacks.
fn chosen_packs(packs: Vec<PackFolder>, asked: Option<String>) -> Result<Vec<PackFolder>, String> {
    let folders = packs
        .iter()
        .map(|pack| (pack.texts.dir.as_str(), pack.texts.manifest.as_str()));
    let manifests = game_content::blocks::parse_manifests(folders)
        .map_err(|e| format!("the packs do not load, no report: {e}"))?;
    let game = match game_content::blocks::choose_game(&manifests, asked.as_deref()) {
        Ok(game) => &game.id,
        Err(ContentError::NoGamePack) => return Ok(packs),
        Err(e @ ContentError::SeveralGamePacks(_)) => return Err(format!("{e} (--game ID)")),
        Err(e) => return Err(e.to_string()),
    };
    let choice = PackChoice {
        game: Some(game.clone()),
        add_ons: game_content::blocks::packs_made_for(&manifests, game),
    };
    let chosen =
        game_content::blocks::choose_packs(&manifests, &choice).map_err(|e| e.to_string())?;
    for (pack, why) in game_content::blocks::packs_left_out(&manifests, game, &chosen.load) {
        eprintln!("note: the pack `{pack}` is not in this report: {why}");
    }
    Ok(packs
        .into_iter()
        .filter(|pack| chosen.load.contains(&pack.id))
        .collect())
}

/// The game pack's `worldgen.ron` checked against the registry, as the server does at start-up
/// (no game pack, or a missing file, is an error there too), with every pack's `world/worldgen/`
/// fragments merged as for a new world.
fn check_worldgen(
    content: &Path,
    loaded: &LoadedPacks,
    settled: Option<&Settled>,
) -> Result<String, String> {
    let game = loaded.game_pack().map_err(|e| e.to_string())?;
    let pack = content.join(&game.id);
    let pack_dir = pack.display().to_string();
    let text = read(&pack.join("world/worldgen.ron"))?;
    match game_content::worldgen::load_worldgen(&text, &loaded.registry) {
        Ok(base) => check_fragments(content, loaded, &base, settled),
        // Its `Display` is `worldgen.ron:line:col: ...`: the folder in front names the file.
        Err(e @ LoadError::Worldgen(_)) => Err(format!("{pack_dir}/{e}")),
        Err(e) => Err(format!("{pack_dir}/world/worldgen.ron: {e}")),
    }
}

/// The game pack's player character with what the packs' wardrobes add to it, as the server reads it at
/// start-up for the players' looks, and how many layers they add. The client reads the images themselves.
fn read_character(
    content: &Path,
    packs: &[PackFolder],
    loaded: &LoadedPacks,
) -> Result<Option<(SkinsDef, usize)>, String> {
    let game = loaded.game_pack().map_err(|e| e.to_string())?;
    let Some(file) = game.character_file().map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    let path = content.join(&game.id).join("player/characters").join(file);
    let shown = path.display().to_string();
    let mut def =
        game_content::skins::load_skins(&shown, &read(&path)?).map_err(|error| match error {
            // Its `Display` names the file already.
            LoadError::Character { .. } => error.to_string(),
            _ => format!("{shown}: {error}"),
        })?;
    let mut files = Vec::with_capacity(packs.len());
    let mut characters = BTreeSet::new();
    let mut own = String::new();
    for pack in packs {
        let manifest = loaded
            .manifest(&pack.id)
            .ok_or_else(|| format!("pack `{}` is not loaded", pack.id))?;
        if let Some(name) = &manifest.player_character {
            let name = format!("{}:{name}", pack.id);
            if pack.id == game.id {
                own.clone_from(&name);
            }
            characters.insert(name);
        }
        let dir = pack.path.join("player/wardrobes");
        let read = if dir.is_dir() {
            read_folder(&dir)?
        } else {
            Vec::new()
        };
        files.push((&pack.texts.dir, manifest, read));
    }
    let wardrobes: Vec<_> = files
        .iter()
        .map(|(dir, manifest, files)| WardrobePack {
            dir,
            manifest,
            files,
        })
        .collect();
    let before = def.layers.len();
    game_content::skins::add_wardrobes(&mut def, &own, &characters, &wardrobes)
        .map_err(|e| e.to_string())?;
    let added = def.layers.len() - before;
    Ok(Some((def, added)))
}

/// The packs' kinds of harm, as a server reads them (ADR 0086).
fn check_harms(packs: &[PackFolder], loaded: &LoadedPacks) -> Result<PackHarms, String> {
    let mut files = Vec::with_capacity(packs.len());
    for pack in packs {
        let dir = pack.path.join("rules/harms");
        files.push(if dir.is_dir() {
            read_folder(&dir)?
        } else {
            Vec::new()
        });
    }
    let sources = packs
        .iter()
        .zip(&files)
        .map(|(pack, files)| {
            let manifest = loaded
                .manifest(&pack.id)
                .ok_or_else(|| format!("pack `{}` is not loaded", pack.id))?;
            Ok(game_content::pack_rules::HarmSource {
                dir: &pack.texts.dir,
                manifest,
                files,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    game_content::pack_rules::load_harms(&sources, loaded).map_err(|e| e.to_string())
}

/// The structures players build, as a server reads them (ADR 0094).
fn check_structures(packs: &[PackFolder], loaded: &LoadedPacks) -> Result<String, String> {
    let files = read_folders(packs, "world/structures")?;
    let mut sources = Vec::with_capacity(packs.len());
    for (pack, files) in packs.iter().zip(&files) {
        sources.push(game_content::pack_rules::StructureSource {
            dir: &pack.texts.dir,
            manifest: manifest_of(pack, loaded)?,
            files,
        });
    }
    let read = game_content::pack_rules::load_structures(&sources, loaded);
    read.map(|all| format!("ok, {} of them", all.iter().len()))
        .map_err(|e| e.to_string())
}

/// The files of the folder `folder` of each pack, none for a pack without it.
fn read_folders(packs: &[PackFolder], folder: &str) -> Result<Vec<Vec<(String, String)>>, String> {
    let folders = packs.iter().map(|pack| {
        let dir = pack.path.join(folder);
        if dir.is_dir() {
            read_folder(&dir)
        } else {
            Ok(Vec::new())
        }
    });
    folders.collect()
}

fn manifest_of<'a>(pack: &PackFolder, loaded: &'a LoadedPacks) -> Result<&'a PackManifest, String> {
    loaded
        .manifest(&pack.id)
        .ok_or_else(|| format!("pack `{}` is not loaded", pack.id))
}

/// The packs' tags of items, as a server reads them (ADR 0092).
fn read_item_tags(packs: &[PackFolder], loaded: &LoadedPacks) -> Result<ItemTags, String> {
    let files = read_folders(packs, "tags/items")?;
    let mut sources = Vec::with_capacity(packs.len());
    for (pack, files) in packs.iter().zip(&files) {
        sources.push(game_content::pack_rules::ItemTagSource {
            dir: &pack.texts.dir,
            manifest: manifest_of(pack, loaded)?,
            files,
        });
    }
    game_content::pack_rules::load_item_tags(&sources, loaded).map_err(|e| e.to_string())
}

/// What goes into the packs' items that hold stacks, as a server reads it.
fn check_holders(packs: &[PackFolder], loaded: &LoadedPacks) -> Result<String, String> {
    let tags = read_item_tags(packs, loaded)
        .map_err(|_| "not read: a tag of items is wrong".to_owned())?;
    let holders =
        game_content::pack_rules::load_holders(loaded, &tags).map_err(|e| e.to_string())?;
    Ok(format!("ok, {} that say what goes in", holders.count()))
}

/// The packs' recipes, as a server reads them (ADR 0092).
fn read_recipes(packs: &[PackFolder], loaded: &LoadedPacks) -> Result<RecipeTable, String> {
    let tags = read_item_tags(packs, loaded)
        .map_err(|_| "not read: a tag of items is wrong".to_owned())?;
    let recipes = read_folders(packs, "crafting/recipes")?;
    let kinds = read_folders(packs, "crafting/recipe_kinds")?;
    let mut sources = Vec::with_capacity(packs.len());
    for ((pack, recipes), kinds) in packs.iter().zip(&recipes).zip(&kinds) {
        sources.push(game_content::recipes::RecipeSource {
            dir: &pack.texts.dir,
            manifest: manifest_of(pack, loaded)?,
            recipes,
            kinds,
        });
    }
    game_content::recipes::load_recipes(&sources, loaded, &tags).map_err(|e| e.to_string())
}

/// How many recipes there are, and those that nothing loaded makes.
fn told_of_recipes(recipes: &RecipeTable, loaded: &LoadedPacks) -> String {
    let nowhere = recipes.made_nowhere(&loaded.screens);
    let count = recipes.recipes().len();
    if nowhere.is_empty() {
        format!("ok, {count} of them")
    } else {
        let nowhere = nowhere.join(", ");
        format!("ok, {count} of them, but no grid of a screen makes: {nowhere}")
    }
}

/// Every way to have something, `None` when the files that say them are refused, as the checks tell.
fn read_making(
    content: &Path,
    packs: &[PackFolder],
    loaded: &LoadedPacks,
    recipes: Option<&RecipeTable>,
) -> Option<Making> {
    let loot = read_loot(packs, loaded).ok()?;
    let game = loaded.game_pack().ok()?;
    let land = read(&content.join(&game.id).join("world/worldgen.ron")).ok()?;
    let fragments = read_folders(packs, "world/worldgen").ok()?;
    let mut texts = vec![land.as_str()];
    texts.extend(fragments.iter().flatten().map(|(_, text)| text.as_str()));
    let scripts = read_folders(packs, "scripts").ok()?;
    let scripted = scripts.iter().any(|files| !files.is_empty());
    let land = land_blocks(&texts, &loaded.registry);
    Some(Making::of(loaded, recipes?, &loot, &land, scripted))
}

/// How many of the items can be had, and those that no file gives.
fn told_of_making(making: &Making) -> String {
    let not = making.not_had();
    let count = making.items.len();
    if not.is_empty() {
        return format!("all {count} items");
    }
    let scripts = if making.scripted {
        " (a script may)"
    } else {
        ""
    };
    format!(
        "{} of {count} items; no file{scripts} gives: {}",
        count - not.len(),
        not.join(", ")
    )
}

/// The packs' sounds, as the client reads them as it starts (ADR 0084), but for the recordings themselves.
fn read_sounds(packs: &[PackFolder], loaded: &LoadedPacks) -> Result<Sounds, String> {
    let sounds = optional_files(packs, "assets/sounds")?;
    let sets = optional_files(packs, "assets/sound_sets")?;
    let ambiences = optional_files(packs, "assets/ambiences")?;
    let looks = optional_files(packs, "assets/blocks")?;
    let folders = sounds.iter().zip(&sets).zip(&ambiences).zip(&looks);
    let mut sources = Vec::with_capacity(packs.len());
    for (pack, (((sounds, sets), ambiences), block_looks)) in packs.iter().zip(folders) {
        sources.push(SoundPack {
            dir: &pack.texts.dir,
            manifest: manifest_of(pack, loaded)?,
            sounds,
            sets,
            ambiences,
            block_looks,
        });
    }
    game_content::sounds::load_sounds(&sources).map_err(|e| e.to_string())
}

/// The packs' particles, as the client reads them as it starts (ADR 0083), but for their pictures.
fn read_particles(packs: &[PackFolder], loaded: &LoadedPacks) -> Result<Particles, String> {
    let effects = optional_files(packs, "assets/particles")?;
    let looks = optional_files(packs, "assets/blocks")?;
    let mut sources = Vec::with_capacity(packs.len());
    for ((pack, effects), block_looks) in packs.iter().zip(&effects).zip(&looks) {
        sources.push(ParticlePack {
            dir: &pack.texts.dir,
            manifest: manifest_of(pack, loaded)?,
            effects,
            block_looks,
        });
    }
    game_content::particles::load_particles(&sources).map_err(|e| e.to_string())
}

/// What the packs' blocks give, and their tables, as a server reads them (ADR 0092).
fn read_loot(
    packs: &[PackFolder],
    loaded: &LoadedPacks,
) -> Result<game_content::loot::PackLoot, String> {
    let tags = read_item_tags(packs, loaded)?;
    let files = read_folders(packs, "crafting/loot")?;
    let groups = read_folders(packs, "tags/loot")?;
    let mut tables = Vec::with_capacity(packs.len());
    for ((pack, files), tags) in packs.iter().zip(&files).zip(&groups) {
        tables.push(game_content::loot::LootSource {
            dir: &pack.texts.dir,
            manifest: manifest_of(pack, loaded)?,
            files,
            tags,
        });
    }
    game_content::loot::load_loot(&tables, loaded, tags).map_err(|e| e.to_string())
}

fn check_loot(packs: &[PackFolder], loaded: &LoadedPacks) -> Result<String, String> {
    let loot = read_loot(packs, loaded)?;
    let mut said = format!(
        "ok, {} tables, {} blocks that do not give themselves",
        loot.tables.len(),
        loot.blocks.len()
    );
    // One may look for an entry in a table's own file, and it is in another's.
    for (table, files) in &loot.changed {
        said.push_str(&format!("; `{table}` changed by {}", files.join(", ")));
    }
    Ok(said)
}

/// The slots where the packs' items are worn, as a server reads them, and how many there are.
fn settle_worn_slots(packs: &[PackFolder], loaded: &mut LoadedPacks) -> Result<String, String> {
    let mut files = Vec::with_capacity(packs.len());
    for pack in packs {
        let dir = pack.path.join("player/worn_slots");
        files.push(if dir.is_dir() {
            read_folder(&dir)?
        } else {
            Vec::new()
        });
    }
    let sources = (packs.iter().zip(&files))
        .map(|(pack, files)| {
            Ok(game_content::worn::WornSlotSource {
                dir: &pack.texts.dir,
                manifest: manifest_of(pack, loaded)?,
                files,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let slots = game_content::worn::load_worn_slots(&sources).map_err(|e| e.to_string())?;
    game_content::worn::settle(loaded, &slots).map_err(|e| e.to_string())?;
    Ok(format!("ok, {} of them", slots.count()))
}

/// The packs' improvements and the items they are on, as a server reads them, and how many there are (ADR 0107).
fn settle_improved(packs: &[PackFolder], loaded: &mut LoadedPacks) -> Result<String, String> {
    let files = read_folders(packs, "rules/improvements")?;
    let mut sources = Vec::with_capacity(packs.len());
    for (pack, files) in packs.iter().zip(&files) {
        sources.push(game_content::improvements::ImprovementSource {
            dir: &pack.texts.dir,
            manifest: manifest_of(pack, loaded)?,
            files,
        });
    }
    let read = game_content::improvements::read_improvements(&sources);
    loaded.rules.improvements = read.map_err(|e| e.to_string())?;
    let tags = read_item_tags(packs, loaded)
        .map_err(|_| "not read: a tag of items is wrong".to_owned())?;
    game_content::pack_rules::settle_improvements(loaded, &tags).map_err(|e| e.to_string())?;
    let count = loaded.rules.improvements.iter().len();
    Ok(format!("ok, {count} of them"))
}

/// The packs' statuses, as a server reads them, and how many there are (ADR 0086).
fn read_statuses(packs: &[PackFolder], loaded: &LoadedPacks) -> Result<PackStatuses, String> {
    let harms = check_harms(packs, loaded).map_err(|_| "not read: a harm is wrong".to_owned())?;
    let files = read_folders(packs, "rules/statuses")?;
    let changes = read_folders(packs, "rules/status_changes")?;
    let mut sources = Vec::with_capacity(packs.len());
    for ((pack, files), changes) in packs.iter().zip(&files).zip(&changes) {
        let manifest = loaded
            .manifest(&pack.id)
            .ok_or_else(|| format!("pack `{}` is not loaded", pack.id))?;
        sources.push(game_content::pack_rules::StatusSource {
            dir: &pack.texts.dir,
            manifest,
            files,
            changes,
        });
    }
    game_content::pack_rules::load_statuses(&sources, loaded, &harms).map_err(|e| e.to_string())
}

/// The packs' emotes, as a server reads them (ADR 0074).
fn read_emotes(packs: &[PackFolder], loaded: &LoadedPacks) -> Result<PackEmotes, String> {
    let mut files = Vec::with_capacity(packs.len());
    for pack in packs {
        let dir = pack.path.join("player/emotes");
        files.push(if dir.is_dir() {
            read_folder(&dir)?
        } else {
            Vec::new()
        });
    }
    let sources = packs
        .iter()
        .zip(&files)
        .map(|(pack, files)| {
            let manifest = loaded
                .manifest(&pack.id)
                .ok_or_else(|| format!("pack `{}` is not loaded", pack.id))?;
            Ok(EmoteSource {
                dir: &pack.texts.dir,
                manifest,
                files,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    game_content::emotes::load_emotes(&sources).map_err(|e| e.to_string())
}

/// The files of `folder` in each pack, an empty list where it has none.
fn optional_files(
    packs: &[PackFolder],
    folder: &str,
) -> Result<Vec<Vec<(String, String)>>, String> {
    (packs.iter())
        .map(|pack| {
            let dir = pack.path.join(folder);
            if dir.is_dir() {
                read_folder(&dir)
            } else {
                Ok(Vec::new())
            }
        })
        .collect()
}

/// The packs' creatures as a server reads them, and their looks as a client does (ADR 0096): each has its
/// look, whose models and pictures are there.
fn check_creatures(packs: &[PackFolder], loaded: &LoadedPacks) -> Result<String, String> {
    let files = optional_files(packs, "creatures")?;
    let changes = optional_files(packs, "creature_changes")?;
    let tags = optional_files(packs, "tags/creatures")?;
    let spawns = optional_files(packs, "world/spawns")?;
    let looks = optional_files(packs, "assets/creatures")?;
    let look_changes = optional_files(packs, "assets/creature_changes")?;
    let of = |pack: &PackFolder| {
        (loaded.manifest(&pack.id)).ok_or_else(|| format!("pack `{}` is not loaded", pack.id))
    };
    let sources = (packs.iter().zip(files.iter().zip(&changes)))
        .zip(tags.iter().zip(&spawns))
        .map(|((pack, (files, changes)), (tags, spawns))| {
            Ok(CreatureSource {
                dir: &pack.texts.dir,
                manifest: of(pack)?,
                files,
                changes,
                tags,
                spawns,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let items = read_item_tags(packs, loaded)?;
    let creatures = game_content::creatures::load_creatures(&sources, loaded, &items)
        .map_err(|e| e.to_string())?;
    let sources = (packs.iter().zip(looks.iter().zip(&look_changes)))
        .map(|(pack, (files, changes))| {
            Ok(CreatureLookPack {
                dir: &pack.texts.dir,
                manifest: of(pack)?,
                files,
                changes,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let looks =
        game_content::creature_looks::load_creature_looks(&sources).map_err(|e| e.to_string())?;
    let mut wrong: Vec<String> = (creatures.iter())
        .filter(|(name, _)| !looks.contains_key(*name))
        .map(|(name, _)| format!("`{name}` has no look in `assets/creatures/`"))
        .collect();
    // Said by its own check when it cannot be read.
    if let Ok(loot) = read_loot(packs, loaded) {
        let unknown = game_content::creatures::unknown_tables(&creatures, &loot);
        wrong.extend(unknown.iter().map(ToString::to_string));
    }
    let unknown = game_content::creatures::unknown_projectiles(&creatures, loaded.items.flights());
    wrong.extend(unknown.iter().map(ToString::to_string));
    if let Ok(statuses) = read_statuses(packs, loaded) {
        let unknown = game_content::creatures::unknown_statuses(&creatures, &statuses);
        wrong.extend(unknown.iter().map(ToString::to_string));
    }
    if let Ok(harms) = check_harms(packs, loaded) {
        let unknown = game_content::creatures::unknown_harms(&creatures, &harms);
        wrong.extend(unknown.iter().map(ToString::to_string));
    }
    for (name, look) in &looks {
        // Each is from the content folder, its pack first: several packs may have a part in a look.
        let there = |file: &str| {
            let (pack, path) = file.split_once('/')?;
            let pack = packs.iter().find(|one| one.id == pack)?;
            Some(pack.path.join(path).is_file())
        };
        let missing = look.files().filter(|file| there(file) != Some(true));
        wrong.extend(missing.map(|file| format!("`{name}`: no file `{file}`")));
    }
    let critters = read_critters(packs, loaded)?;
    wrong.extend(
        (critters.iter())
            .filter(|(_, critter)| !looks.contains_key(&critter.look))
            .map(|(name, critter)| format!("the critter `{name}`: no look `{}`", critter.look)),
    );
    if wrong.is_empty() {
        Ok(format!(
            "ok, {} of them, {} files say where some come from; {} kinds of critters",
            creatures.iter().len(),
            creatures.spawns().len(),
            critters.len()
        ))
    } else {
        Err(wrong.join("\n"))
    }
}

/// The small life of the packs, as a client reads it (ADR 0103).
fn read_critters(packs: &[PackFolder], loaded: &LoadedPacks) -> Result<CritterKinds, String> {
    let files = optional_files(packs, "assets/critters")?;
    let sources = (packs.iter().zip(&files))
        .map(|(pack, files)| {
            let manifest = (loaded.manifest(&pack.id))
                .ok_or_else(|| format!("pack `{}` is not loaded", pack.id))?;
            Ok(CritterPack {
                dir: &pack.texts.dir,
                manifest,
                files,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    game_content::critters::load_critters(&sources, &loaded.tags).map_err(|e| e.to_string())
}

/// What each character plays (ADR 0074), slot by slot, from which file and over which ones.
fn check_animations(
    packs: &[PackFolder],
    loaded: &LoadedPacks,
    emotes: Option<&PackEmotes>,
) -> Result<String, String> {
    let mut files = Vec::with_capacity(packs.len());
    let mut characters = BTreeSet::new();
    for pack in packs {
        let dir = pack.path.join("assets/animations");
        let manifest = loaded
            .manifest(&pack.id)
            .ok_or_else(|| format!("pack `{}` is not loaded", pack.id))?;
        if let Some(name) = &manifest.player_character {
            characters.insert(format!("{}:{name}", pack.id));
        }
        let read = if dir.is_dir() {
            read_folder(&dir)?
        } else {
            Vec::new()
        };
        files.push((manifest, read));
    }
    let sources: Vec<_> = packs
        .iter()
        .zip(&files)
        .map(|(pack, (manifest, files))| AnimationPack {
            dir: &pack.texts.dir,
            manifest,
            files,
        })
        .collect();
    let animations = game_content::animations::load_animations(&sources, &characters)
        .map_err(|e| e.to_string())?;
    let mut said = "ok".to_owned();
    for (character, animations) in &animations {
        if let [line, ..] = animations.about_nothing(&loaded.items).as_slice() {
            return Err(line.clone());
        }
        if let Some([line, ..]) = emotes
            .map(|emotes| animations.unmatched_emotes(emotes))
            .as_deref()
        {
            return Err(format!("{character}: {line}"));
        }
        for line in animations.report() {
            said.push_str(&format!("\n    {character}: {line}"));
        }
    }
    Ok(said)
}

/// What the packs' items look like in the hand (ADR 0023) and on `character`, which have no look, and what the slots
/// where they are worn show. The client reads the models and pictures themselves.
fn check_items_in_hand(
    packs: &[PackFolder],
    loaded: &LoadedPacks,
    character: Option<&(SkinsDef, usize)>,
) -> Result<String, String> {
    let mut files = Vec::with_capacity(packs.len());
    for pack in packs {
        let dir = pack.path.join("assets/items");
        let manifest = loaded
            .manifest(&pack.id)
            .ok_or_else(|| format!("pack `{}` is not loaded", pack.id))?;
        let read = if dir.is_dir() {
            read_folder(&dir)?
        } else {
            Vec::new()
        };
        files.push((pack, manifest, read));
    }
    let sources: Vec<_> = files
        .iter()
        .map(|(pack, manifest, files)| ItemLookPack {
            dir: &pack.texts.dir,
            manifest,
            files,
        })
        .collect();
    let looks = game_content::item_looks::load_item_looks(&sources).map_err(|e| e.to_string())?;
    for (name, look) in &looks {
        let model = match &look.drawn {
            ItemDrawn::Model(path) => Some(path.as_str()),
            ItemDrawn::Picture(_) | ItemDrawn::Block => None,
        };
        for path in model.into_iter().chain(look.pictures()) {
            // Beside the folder of any pack: the content folder.
            let folder = packs.iter().find_map(|pack| pack.path.parent());
            if !folder.is_some_and(|folder| folder.join(path).is_file()) {
                return Err(format!("{}: `{name}`: no file {path}", look.file));
            }
        }
    }
    let mut said = format!("ok, {} looks", looks.len());
    for line in game_content::item_looks::check_item_looks(&looks, &loaded.items) {
        said.push_str(&format!("\n    {}", line?));
    }
    for look in looks.values() {
        let unknown = character.map(|(character, _)| character.unknown_to(&look.worn));
        if let Some(line) = unknown.iter().flatten().next() {
            return Err(format!("{}: `worn`: {line}", look.file));
        }
    }
    let mut files = Vec::new();
    for pack in packs {
        let path = pack.path.join("assets/ui/worn_slots.ron");
        if path.is_file() {
            files.push((
                pack.texts.dir.as_str(),
                manifest_of(pack, loaded)?,
                read(&path)?,
            ));
        }
    }
    let files = files
        .iter()
        .map(|(dir, manifest, text)| (*dir, *manifest, text.as_str()));
    let slots = game_content::worn_looks::load_worn_looks(files).map_err(|e| e.to_string())?;
    for (slot, look) in &slots.slots {
        let (pack, stem) = look.picture.split_once(':').unwrap_or_default();
        let picture = format!("assets/textures/gui/{stem}.png");
        let of = packs.iter().find(|one| one.id == pack);
        if !of.is_some_and(|pack| pack.path.join(&picture).is_file()) {
            return Err(format!("the empty slot `{slot}`: no file {pack}/{picture}"));
        }
    }
    said.push_str(&format!(
        "\n    {} empty slots have a picture",
        slots.slots.len()
    ));
    Ok(said)
}

/// Every pack's screens (ADR 0071) by id: definitions, looks and the textures they name.
fn load_screens(
    packs: &[PackFolder],
    loaded: &LoadedPacks,
) -> Result<BTreeMap<String, Screen>, String> {
    let mut read_packs = Vec::with_capacity(packs.len());
    for pack in packs {
        let optional = |folder: &str| {
            let dir = pack.path.join(folder);
            if dir.is_dir() {
                pack_files::read_folder(&dir)
            } else {
                Ok(Vec::new())
            }
        };
        let textures_dir = pack.path.join("assets/textures/gui");
        let textures: Vec<String> = if textures_dir.is_dir() {
            // Only the images are named; their `.mossmeta` is not a texture.
            game_content::listing::folder_listing(pack_files::entries(&textures_dir)?)
                .into_iter()
                .map(|(name, _)| name)
                .filter(|name| !game_content::texture_meta::is_texture_meta(name))
                .collect()
        } else {
            Vec::new()
        };
        let manifest = loaded
            .manifest(&pack.id)
            .ok_or_else(|| format!("pack `{}` is not loaded", pack.id))?;
        read_packs.push((
            manifest,
            optional("screens")?,
            optional("assets/screens")?,
            textures,
        ));
    }
    let sources: Vec<ScreenPack<'_, String>> = packs
        .iter()
        .zip(&read_packs)
        .map(
            |(pack, (manifest, definitions, looks, textures))| ScreenPack {
                dir: &pack.texts.dir,
                manifest,
                definitions,
                looks,
                textures,
            },
        )
        .collect();
    game_content::screens::load_screens(&sources).map_err(|e| e.to_string())
}

/// What the packs' skies look like (ADR 0080), and what none shows: the look of a sky
/// without rules, the changes of a biome or a weather that its rules do not list.
fn check_sky_looks(packs: &[PackFolder], loaded: &LoadedPacks) -> Result<String, String> {
    let mut read = Vec::with_capacity(packs.len());
    for pack in packs {
        let dir = pack.path.join("assets/skies");
        let manifest = loaded
            .manifest(&pack.id)
            .ok_or_else(|| format!("pack `{}` is not loaded", pack.id))?;
        let files = if dir.is_dir() {
            read_folder(&dir)?
        } else {
            Vec::new()
        };
        read.push((pack, manifest, files));
    }
    let sources: Vec<_> = read
        .iter()
        .map(|(pack, manifest, files)| SkyPack {
            dir: &pack.texts.dir,
            manifest,
            files,
        })
        .collect();
    let looks = game_content::skies::looks::load_sky_looks(&sources).map_err(|e| e.to_string())?;
    for (sky, look) in &looks {
        for (image, squares) in look.images() {
            check_sky_image(packs, image, squares).map_err(|e| format!("`{sky}`: {e}"))?;
        }
    }
    let mut said = format!("ok, {}", looks.len());
    for (name, look) in &looks {
        let Some((_, rules)) = loaded.skies.iter().find(|(sky, _)| sky == name) else {
            said.push_str(&format!("\n    `{name}` is the look of no sky"));
            continue;
        };
        for unseen in look.unlisted(rules) {
            said.push_str(&format!(
                "\n    `{name}` changes `{unseen}`, which its rules do not list"
            ));
        }
    }
    Ok(said)
}

/// The image `name` (`pack:stem`) of a sky, there and of the size of `squares` side by side.
fn check_sky_image(packs: &[PackFolder], name: &str, squares: u16) -> Result<(), String> {
    let (pack, stem) = name.split_once(':').unwrap_or_default();
    let folder = (packs.iter().find(|found| found.id == pack))
        .ok_or_else(|| format!("`{name}`: no pack `{pack}`"))?;
    let path = folder.path.join(IMAGES).join(format!("{stem}.png"));
    let bytes = std::fs::read(&path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    // A PNG file says its size first: its mark, the length and the name of a chunk, the two sides.
    let side = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    let problem = match (bytes.starts_with(b"\x89PNG"), side(16), side(20)) {
        (true, Some(width), Some(height)) => image_problem(width, height, squares),
        _ => Some("not a PNG file".to_owned()),
    };
    problem.map_or(Ok(()), |problem| {
        Err(format!("{}: {problem}", path.display()))
    })
}

/// Every pack's settings and actions, whose texts are added to `texts`.
fn check_options(packs: &[PackFolder], texts: &mut BTreeSet<String>) -> Result<String, String> {
    let (mut settings, mut actions) = (0, 0);
    for pack in packs {
        let file = pack.path.join("client_settings.ron");
        if file.is_file() {
            let shown = file.display().to_string();
            let read = game_content::client_options::load_client_settings(&shown, &read(&file)?);
            for setting in read.map_err(|e| e.to_string())? {
                texts.extend(setting.text_keys(&pack.id));
                settings += 1;
            }
        }
        let file = pack.path.join("client_actions.ron");
        if file.is_file() {
            let shown = file.display().to_string();
            let read = game_content::client_options::load_client_actions(&shown, &read(&file)?);
            for action in read.map_err(|e| e.to_string())? {
                texts.insert(action.text_key(&pack.id));
                actions += 1;
            }
        }
    }
    Ok(format!("ok, {settings} setting(s), {actions} action(s)"))
}

/// Every pack's language files (ADR 0073); those that hold go to `languages`.
fn read_languages(
    packs: &[PackFolder],
    languages: &mut Vec<PackLanguage>,
) -> Result<String, String> {
    let mut files = Vec::with_capacity(packs.len());
    for pack in packs {
        let dir = pack.path.join("assets/lang");
        files.push(if dir.is_dir() {
            pack_files::read_folder(&dir)?
        } else {
            Vec::new()
        });
    }
    let sources: Vec<LanguageSource<'_, String>> = packs
        .iter()
        .zip(&files)
        .map(|(pack, files)| LanguageSource {
            dir: &pack.texts.dir,
            pack: &pack.id,
            files,
        })
        .collect();
    let (read, errors) = game_content::lang::parse_languages(&sources);
    let count = read.len();
    languages.extend(read);
    if errors.is_empty() {
        Ok(format!("ok, {count} file(s)"))
    } else {
        Err(LoadError::Invalid(errors).to_string())
    }
}

/// The packs' `world/worldgen/` fragments merged into `base`.
fn check_fragments(
    content: &Path,
    loaded: &LoadedPacks,
    base: &game_content::worldgen::WorldgenSettings,
    settled: Option<&Settled>,
) -> Result<String, String> {
    let mut files = Vec::new();
    for manifest in &loaded.manifests {
        let folder = content.join(&manifest.id).join("world/worldgen");
        if folder.is_dir() {
            for (name, text) in pack_files::read_folder(&folder)? {
                let file = game_content::worldgen::fragment_file(&manifest.id, &name)?;
                files.push((manifest.id.as_str(), file, text));
            }
        }
    }
    let sources: Vec<game_content::worldgen::FragmentSource<'_>> = files
        .iter()
        .map(|(pack, file, text)| game_content::worldgen::FragmentSource { pack, file, text })
        // Those of the realms are merged with the realms.
        .filter(|source| source.changes(game_content::realms::MAIN_REALM))
        .collect();
    let merged = game_content::worldgen::merge_worldgen(base, &sources, &loaded.registry)
        .map_err(|e| e.to_string())?;
    // The biomes that the skies, the loot and the creatures name are of this land; those of the skies alone when the
    // rest is refused already.
    let lands = [&merged, base];
    let unknown = match settled {
        Some(settled) => settled.unknown_biomes(&loaded.skies, &lands),
        None => match game_content::pack_rules::unknown_sky_biomes(&loaded.skies, &lands) {
            errors if errors.is_empty() => Ok(()),
            errors => Err(LoadError::Invalid(errors)),
        },
    };
    unknown.map_err(|e| e.to_string())?;
    Ok(match files.len() {
        0 => "ok".to_owned(),
        n => format!("ok, {n} fragment(s) merged"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a server starts with passes here: each check reads the packs by itself, and one that is not told of a new
    /// kind of file refuses what the game accepts.
    #[test]
    fn the_shipped_packs_pass_every_check() {
        assert_eq!(run(std::iter::empty()), Ok(true));
    }
}
