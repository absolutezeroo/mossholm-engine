//! Reads the projectiles of a set of packs (`projectiles/<name>.ron`), every error collected. The harms and the
//! statuses they name are looked for once those are read ([`crate::pack_rules`]).

use std::collections::{BTreeMap, BTreeSet};

use super::{
    Flight, FlightTable, MAX_PROJECTILE_FILE_BYTES, MAX_PROJECTILES, MAX_THROUGH, PackProjectiles,
    ProjectileRules,
};
use crate::block_names::{TaggedBlocks, blocks_named};
use crate::pack::PackManifest;
use crate::{ContentError, file_stem, parse_ron_with};

/// One pack's projectiles as the loader has them.
pub(crate) struct ProjectilePack<'a, S> {
    /// Its folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `projectiles/`: `(file name, contents)`.
    pub files: &'a [(S, S)],
}

/// What the packs say of what flies.
#[derive(Default)]
pub(crate) struct LoadedProjectiles {
    pub flights: FlightTable,
    pub rules: PackProjectiles,
}

/// The projectiles of `packs`, `blocks` being those there are and their tags. One that breaks a rule is left out and
/// told in `errors`.
pub(crate) fn load_projectiles<S: AsRef<str>>(
    packs: &[ProjectilePack<'_, S>],
    blocks: (&BTreeSet<&str>, &TaggedBlocks<'_>),
    errors: &mut Vec<ContentError>,
) -> LoadedProjectiles {
    let mut read: BTreeMap<String, (ProjectileRules, Flight)> = BTreeMap::new();
    for pack in packs {
        for (path, text) in pack.files {
            let (path, text) = (path.as_ref(), text.as_ref());
            let file = format!("{}/projectiles/{path}", pack.dir);
            let Some(stem) = file_stem(path, "ron") else {
                errors.push(ContentError::InvalidFileName {
                    file,
                    extension: "ron",
                });
                continue;
            };
            let rules = match parse(&file, text) {
                Ok(rules) => rules,
                Err(error) => {
                    errors.push(error);
                    continue;
                }
            };
            let mut found = rules.problems(pack.manifest);
            if rules.through.len() > MAX_THROUGH {
                found.push(format!("`through` takes up to {MAX_THROUGH} names"));
            }
            let named = rules.through.get(..MAX_THROUGH).unwrap_or(&rules.through);
            let through = blocks_named(pack.manifest, ("through", named), blocks, &mut found);
            let flight = rules.told(through.into_iter().collect());
            found.extend(flight.problem());
            if found.is_empty() {
                read.insert(format!("{}:{stem}", pack.manifest.id), (rules, flight));
            }
            errors.extend(found.into_iter().map(|message| wrong(&file, message)));
        }
    }
    if read.len() > MAX_PROJECTILES {
        let message = format!("{}, at most {MAX_PROJECTILES}", read.len());
        errors.push(wrong("projectiles", message));
        return LoadedProjectiles::default();
    }
    let told = read
        .iter()
        .map(|(name, (_, flight))| (name.clone(), flight.clone()));
    let flights = FlightTable::new(told.collect()).unwrap_or_else(|message| {
        errors.push(wrong("projectiles", message));
        FlightTable::default()
    });
    let rules = read.into_iter().map(|(name, (rules, _))| (name, rules));
    LoadedProjectiles {
        flights,
        rules: PackProjectiles(rules.collect()),
    }
}

fn wrong(at: &str, message: String) -> ContentError {
    ContentError::Projectile {
        at: at.to_owned(),
        message,
    }
}

fn parse(file: &str, text: &str) -> Result<ProjectileRules, ContentError> {
    if text.len() > MAX_PROJECTILE_FILE_BYTES {
        let message = format!("a file of more than {MAX_PROJECTILE_FILE_BYTES} bytes");
        return Err(wrong(file, message));
    }
    // `implicit_some`: the file writes `strikes: (harm: ..)`, not `Some(..)`.
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    parse_ron_with(&options, text).map_err(|error| ContentError::Parse {
        file: file.to_owned(),
        error,
    })
}
