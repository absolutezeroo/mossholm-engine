//! Looks up what the items of a set of packs throw, once the tags of items are read, and what the projectiles
//! name, once the harms and the statuses are (ADR 0106).

use crate::blocks::LoadedPacks;
use crate::items::{ItemError, ItemTags, named};
use crate::{ContentError, LoadError};

/// Gives each item of `loaded` that throws another the ones it takes, by itself or by one of the `tags`. Every error is
/// collected.
pub fn settle_thrown(loaded: &mut LoadedPacks, tags: &ItemTags) -> Result<(), LoadError> {
    let mut errors = unknown_names(loaded);
    let mut found = Vec::new();
    for (name, rules) in loaded.rules.thrown.throws() {
        let (Some(takes), Some(item)) = (&rules.takes, loaded.items.id_of(name)) else {
            continue;
        };
        let pack = name.split_once(':').map_or("", |(pack, _)| pack);
        let names = std::slice::from_ref(takes);
        let (items, mut problems) = named(names, loaded.manifest(pack), &loaded.items, tags);
        if items.is_empty() && problems.is_empty() {
            problems.push(format!("no item is in `{takes}`"));
        }
        errors.extend(problems.into_iter().map(|problem| wrong(name, problem)));
        found.push((name.to_owned(), item, items));
    }
    for (name, item, items) in found {
        let takes = items.into_iter().collect();
        if let Err(problem) = loaded.items.set_ammunition(item, takes) {
            errors.push(wrong(&name, problem));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(LoadError::Invalid(errors))
    }
}

/// The names in the projectiles of `loaded` that nothing has.
fn unknown_names(loaded: &LoadedPacks) -> Vec<ContentError> {
    let rules = &loaded.rules;
    let found = rules.projectiles.unknown_names(
        |harm| rules.harms.iter().any(|(name, _)| name == harm),
        |status| rules.statuses.iter().any(|(name, _)| name == status),
    );
    let shown = loaded.items.flights().iter().filter_map(|(name, flight)| {
        let item = flight.shows.as_ref()?;
        let known = loaded.items.id_of(item).is_some();
        (!known).then(|| {
            (
                name.to_owned(),
                format!("no loaded pack has the item `{item}`"),
            )
        })
    });
    (found.into_iter().chain(shown))
        .map(|(name, message)| ContentError::Projectile {
            at: format!("projectile `{name}`"),
            message,
        })
        .collect()
}

fn wrong(item: &str, problem: String) -> ContentError {
    let (pack, stem) = item.split_once(':').unwrap_or(("", item));
    ContentError::Item {
        at: format!("{pack}/items/{stem}.ron"),
        error: ItemError::BadThrown {
            name: item.to_owned(),
            section: "throws",
            problem,
        },
    }
}
