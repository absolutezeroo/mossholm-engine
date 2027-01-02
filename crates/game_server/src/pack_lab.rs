//! What the files of a pack promise, played on the server's own rules (`docs/specs/playtesting.md`, "The pack lab"):
//! behind `cargo xtask qa content`. Each section that the file of an item says makes one check or more
//! ([`checks_of`]); each check is played by a case of its own (`items`) on a player of its own (`bench`), or is told as
//! a hole. A case works out what to expect from the file by itself, and reads what came of it in the world: asking the
//! rule it tries what to expect would hide that rule's mistakes.
//!
//! No script runs here, and no world is read nor written.

mod bench;
mod items;
mod ledger;
mod notes;

use std::any::Any;
use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use game_content::items::{ConsumedRules, Durability, ItemType, UseCosts};
use game_voxel::BlockRegistry;

use crate::pack_files::read_block_files;
use crate::world::PackWorldgen;
use bench::Bench;
pub use ledger::{Count, Entry, Ledger, Outcome};
use notes::Notes;

/// What is checked.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PackLab {
    /// The pack whose things are checked, one of those loaded; `None`: the game pack.
    pub pack: Option<String>,
    /// Where the packs were read, for what this one says of its checks (`tests/lab/`).
    pub content_dir: PathBuf,
}

#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum PackLabError {
    #[error("no pack `{0}` is loaded")]
    NoPack(String),
    #[error("{0}")]
    Read(String),
    #[error("what the pack says of its checks:{}", .0.iter().map(|wrong| format!("\n  - {wrong}")).collect::<String>())]
    Notes(Vec<String>),
}

/// Checks the items of a pack, and those of others that it changes, with the content of a world to be made of `blocks`
/// and `content`.
pub fn run_pack_lab(
    blocks: &BlockRegistry,
    content: &PackWorldgen,
    lab: &PackLab,
) -> Result<Ledger, PackLabError> {
    let pack = lab.pack.as_deref().unwrap_or(&content.pack);
    if !content.packs.ids.iter().any(|id| id == pack) {
        return Err(PackLabError::NoPack(pack.to_owned()));
    }
    let sections = &content.rules.item_sections;
    let is_its_own = |name: &str| name.split_once(':').is_some_and(|(of, _)| of == pack);
    let checks: Vec<(&ItemType, String)> = (content.content.items.iter())
        .map(|(_, item)| item)
        .filter(|item| is_its_own(&item.name) || sections.is_changed_by(&item.name, pack))
        .flat_map(|item| {
            let asked = items::Asked::new(item, "", &content.rules);
            let checks = checks_of(item, sections.of(&item.name), asked.consumed);
            checks.into_iter().map(move |check| (item, check))
        })
        .collect();
    let named = (checks.iter())
        .map(|(item, check)| (item.name.clone(), check.clone()))
        .collect();
    let notes = notes_of(&lab.content_dir.join(pack), &named)?;

    let mut bench = None;
    let entries = checks.into_iter().map(|(item, check)| {
        let note = notes.of(&item.name, &check);
        let outcome = match (note, items::case_of(&check)) {
            (Some(Outcome::Excluded(why)), _) => Outcome::Excluded(why.clone()),
            (_, Some(case)) => played(
                &mut bench,
                || Bench::new(blocks, content),
                |bench| case(bench, &items::Asked::new(item, &check, &content.rules)),
            ),
            (Some(told), None) => told.clone(),
            (None, None) if check == TAGS => {
                Outcome::Excluded("a name that other files aim at".to_owned())
            }
            (None, None) => Outcome::Missing,
        };
        Entry {
            thing: item.name.clone(),
            check,
            outcome,
        }
    });
    Ok(Ledger::new(entries.collect()))
}

/// The section of an item that does nothing by itself.
const TAGS: &str = "tags";

/// What there is to check of `item`, whose file says `sections`. One that this does not know is a check like the others,
/// which no case plays: it is then told as missing.
fn checks_of(
    item: &ItemType,
    sections: &[&'static str],
    consumed: Option<&ConsumedRules>,
) -> Vec<String> {
    let mut checks = Vec::new();
    for &section in sections {
        match section {
            "tool" => {
                let classes = item.tools.iter().map(|tool| &tool.class);
                checks.extend(classes.map(|class| format!("tool.{class}")));
                // What it gets out of the blocks that ask for one as good.
                let tiers = item.tools.iter().filter(|tool| tool.tier > 0);
                checks.extend(tiers.map(|tool| format!("tier.{}", tool.class)));
            }
            "durability" => {
                let causes = worn_by(item);
                // A wear that nothing brings about, as far as the files say.
                if causes.is_empty() {
                    checks.push(section.to_owned());
                }
                checks.extend((causes.into_iter()).map(|cause| format!("{section}.{cause}")));
                if (item.durability.as_ref()).is_some_and(|wears| !wears.mends.is_empty()) {
                    checks.push(format!("{section}.mends"));
                }
            }
            "consumed" => {
                checks.push(section.to_owned());
                let parts = consumed.map_or([("", false); 3], |does| {
                    // Without `..`: a field more is played by `consumed`, or is named here.
                    let ConsumedRules {
                        takes_s: _,
                        while_under,
                        gauges: _,
                        gives,
                        ends,
                        ends_all,
                        leaves: _,
                    } = does;
                    [
                        ("while_under", !while_under.is_empty()),
                        ("ends", *ends_all || !ends.is_empty()),
                        ("chance", gives.iter().any(|given| given.chance < 100)),
                    ]
                });
                let said = parts.into_iter().filter(|(_, said)| *said);
                checks.extend(said.map(|(part, _)| format!("{section}.{part}")));
            }
            _ => checks.push(section.to_owned()),
        }
    }
    checks
}

/// What wears `item`, of all that it can do: a cost of 0 is none.
fn worn_by(item: &ItemType) -> Vec<&'static str> {
    let Some(durability) = &item.durability else {
        return Vec::new();
    };
    // Without `..`: a field more has its check, here or in `checks_of`, or a reason to have none.
    let Durability {
        max: _,
        costs,
        // A check of its own.
        mends: _,
        // Seen by whatever takes the last use.
        at_end: _,
    } = durability;
    let UseCosts {
        mine,
        told,
        work,
        strike,
        throw,
        guard,
        harmed,
    } = costs;
    let lets_go = item.drawn.is_some() || item.throws.is_some();
    let causes = [
        ("mine", *mine > 0 && !item.tools.is_empty()),
        ("consumed", item.consumed.is_some()),
        ("use", *told > 0),
        // Every item has a cost of 1 for it, whether it works a block or not: the blocks say which do.
        ("work", *work > 1),
        ("strike", *strike > 0 && item.strikes.is_some()),
        ("throw", *throw > 0 && lets_go),
        ("guard", *guard > 0 && item.drawn.is_some()),
        ("harmed", harmed.values().any(|cost| *cost > 0)),
    ];
    let does = causes.into_iter().filter(|(_, does)| *does);
    does.map(|(cause, _)| cause).collect()
}

/// What the pack in `dir` says of its `checks`.
fn notes_of(dir: &Path, checks: &BTreeSet<(String, String)>) -> Result<Notes, PackLabError> {
    let (scenarios, lab) = (dir.join("tests"), dir.join("tests/lab"));
    if !lab.is_dir() {
        return Ok(Notes::default());
    }
    let read = |dir: &Path| {
        read_block_files(dir).map_err(|error| PackLabError::Read(format!("{error:#}")))
    };
    let scenarios: BTreeSet<String> = (read(&scenarios)?.into_iter())
        .filter_map(|(name, _)| Some(name.strip_suffix(".ron")?.to_owned()))
        .collect();
    let files = read(&lab)?;
    Notes::read(&dir.display().to_string(), &files, &scenarios, checks).map_err(PackLabError::Notes)
}

/// Plays `case` on a new player of the bench, made by `make` if there is none yet. A panic is a failure of this check
/// alone: what it left half done goes with its bench.
fn played(
    bench: &mut Option<Result<Bench, String>>,
    make: impl FnOnce() -> Result<Bench, String>,
    case: impl FnOnce(&mut Bench) -> Result<(), Outcome>,
) -> Outcome {
    let played = catch_unwind(AssertUnwindSafe(|| match bench.get_or_insert_with(make) {
        Ok(bench) => match bench.someone_new() {
            Ok(()) => case(bench).err().unwrap_or(Outcome::Passed),
            Err(why) => Outcome::Blocked(why),
        },
        Err(why) => Outcome::Blocked(why.clone()),
    }));
    played.unwrap_or_else(|panic| {
        *bench = None;
        Outcome::Failed {
            expected: "no panic".to_owned(),
            found: format!("a panic ({})", said(&*panic)),
        }
    })
}

/// The words of a panic.
fn said(panic: &(dyn Any + Send)) -> &str {
    let text = panic.downcast_ref::<String>().map(String::as_str);
    (text.or_else(|| panic.downcast_ref::<&str>().copied())).unwrap_or("without a word")
}

#[cfg(test)]
mod tests;
