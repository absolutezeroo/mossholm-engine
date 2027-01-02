//! What each name that packs say a thing had before is today, held against all that the packs have.

use std::collections::{BTreeMap, BTreeSet};

use crate::blocks::LoadedPacks;
use crate::creatures::PackCreatures;
use crate::pack::PackManifest;
use crate::realms::PackRealms;
use crate::renamed::{NameKind, Renames};
use crate::{ContentError, LoadError};

/// What `loaded`, `creatures` and `realms` have by name that had another one: what the packs write (`former_names`), then what
/// follows of it where nothing is written. A pack that had another id had all its names under it (`former_ids`); the item
/// that a block makes was named as the block was (`aliases`).
///
/// Refused: a name of today that is nobody's or another pack's, a former one that something still has, and one that two
/// things had. Every error is collected.
pub fn load_renames(
    loaded: &LoadedPacks,
    creatures: &PackCreatures,
    realms: &PackRealms,
) -> Result<Renames, LoadError> {
    let mut errors = Vec::new();
    let mut renames = Vec::new();
    for kind in NameKind::ALL {
        let there = names(kind, loaded, creatures, realms);
        let mut written: BTreeMap<String, (&str, String)> = BTreeMap::new();
        for pack in &loaded.manifests {
            for (former, today) in pack.former_names.of(kind) {
                let (former, today) = (whole(pack, former), whole(pack, today));
                let problem = if !there.contains(today.as_str()) || !is_of(pack, &today) {
                    Some(format!("this pack has no `{today}`"))
                } else if there.contains(former.as_str()) {
                    Some("something has this name still".to_owned())
                } else {
                    let other = written.get(&former);
                    other.map(|(other, _)| format!("pack `{other}` says it too"))
                };
                if let Some(message) = problem {
                    errors.push(ContentError::FormerName {
                        pack: pack.id.clone(),
                        field: kind.field(),
                        former,
                        message,
                    });
                } else {
                    written.insert(former, (&pack.id, today));
                }
            }
        }
        let implied = implied(kind, loaded, &there, &written);
        let written = (written.into_iter()).map(|(former, (_, today))| (former, today));
        let all = implied.into_iter().chain(written);
        renames.extend(all.map(|(former, today)| (kind, former, today)));
    }
    if errors.is_empty() {
        Ok(renames.into_iter().collect())
    } else {
        Err(LoadError::Invalid(errors))
    }
}

/// `name` whole: of `pack` when it says no other.
fn whole(pack: &PackManifest, name: &str) -> String {
    if name.contains(':') {
        name.to_owned()
    } else {
        format!("{}:{name}", pack.id)
    }
}

fn is_of(pack: &PackManifest, name: &str) -> bool {
    name.split_once(':').is_some_and(|(id, _)| id == pack.id)
}

/// The names of `kind` that the packs have.
fn names<'a>(
    kind: NameKind,
    loaded: &'a LoadedPacks,
    creatures: &'a PackCreatures,
    realms: &'a PackRealms,
) -> BTreeSet<&'a str> {
    let rules = &loaded.rules;
    match kind {
        NameKind::Block => loaded.sources.keys().map(String::as_str).collect(),
        NameKind::Item => (loaded.items.iter())
            .map(|(_, item)| item.name.as_str())
            .collect(),
        NameKind::Improvement => rules.improvements.iter().map(|(name, _)| name).collect(),
        NameKind::Creature => creatures.iter().map(|(name, _)| name).collect(),
        NameKind::Spawn => creatures.spawns().map(|(name, _)| name).collect(),
        NameKind::Gauge => loaded.gauges.iter().map(|(name, _)| name).collect(),
        NameKind::CreatureGauge => (creatures.iter())
            .flat_map(|(_, creature)| creature.gauges.iter())
            .map(|(name, _)| name)
            .collect(),
        NameKind::Status => rules.statuses.iter().map(|(name, _)| name).collect(),
        NameKind::Mode => loaded.modes.iter().map(|(name, _)| name).collect(),
        NameKind::Inventory => (loaded.modes.iter())
            .filter_map(|(_, mode)| mode.inventory.as_deref())
            .collect(),
        NameKind::Danger => (rules.dangers.listed().into_iter())
            .map(|(name, _)| name)
            .collect(),
        NameKind::Realm => realms.iter().map(|(name, _)| name).collect(),
    }
}

/// The former names of `kind` that no pack writes and that follow from others. One that two things would have had is
/// nobody's: what bears it stays as it is.
fn implied(
    kind: NameKind,
    loaded: &LoadedPacks,
    there: &BTreeSet<&str>,
    written: &BTreeMap<String, (&str, String)>,
) -> BTreeMap<String, String> {
    let mut all: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut follows = |former: String, today: &str| {
        if there.contains(former.as_str()) || written.contains_key(&former) {
            return;
        }
        all.entry(former)
            .and_modify(|found| {
                if found.as_deref() != Some(today) {
                    *found = None;
                }
            })
            .or_insert_with(|| Some(today.to_owned()));
    };
    for pack in &loaded.manifests {
        // Today's names, and those this pack gave up under the id it has: both were under the ids it had.
        let own = there.iter().map(|&name| (name, name));
        let given = (written.iter()).map(|(former, (_, today))| (former.as_str(), today.as_str()));
        for (name, today) in own.chain(given) {
            let Some((_, path)) = name.split_once(':').filter(|(id, _)| *id == pack.id) else {
                continue;
            };
            for former in &pack.former_ids {
                follows(format!("{former}:{path}"), today);
            }
        }
    }
    if matches!(kind, NameKind::Block | NameKind::Item) {
        for block in loaded.registry.type_defs() {
            if there.contains(block.name.as_str()) {
                for alias in &block.aliases {
                    follows(alias.clone(), &block.name);
                }
            }
        }
    }
    (all.into_iter())
        .filter_map(|(former, today)| Some((former, today?)))
        .collect()
}

#[cfg(test)]
mod tests;
