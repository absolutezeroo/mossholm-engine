//! A world whose land another version of the generator's code made (ADR 0020, amendment of
//! 2026-12-25). What players went to is saved and stays; the rest is generated when someone comes, and
//! this build only has its own generator: a seam then shows where the two meet. A person decides that,
//! not the build.
//!
//! [`accept_new_land`] works as the repair of the spawn area does (`spawn_repair.rs`): it refuses
//! without the consent token of exactly that change ([`ConsentToken::for_new_land`]), then backs the
//! world up, checks the backup, and records in `world_meta` (`land_version`) the version whose land the
//! world goes on with: `world.ron` is never written again. It asks once for each new version. A world
//! never started has no land yet: it goes on without asking. One that went on with a *newer* build's
//! land does not open here: its blocks may be ones this build does not write, and going back would show
//! a second seam. Start-up only: blocking calls before the app runs (INV-09).

use std::path::{Path, PathBuf};

use bevy::log::warn;
use game_content::missing::ConsentToken;
use game_persistence::{BackupError, DbError, MetaKey, WorldProbe};
use game_worldgen::{GENERATOR_VERSION, SUPPORTED_GENERATOR_VERSIONS};

use crate::opening::database::LoadedWorld;
use crate::opening::missing_content::{BACKUPS_DIR, back_up_open_world, folder_id};
use crate::world::DATABASE_FILE;
use crate::world::folder::{Mismatch, read_meta};

#[cfg(test)]
mod tests;

/// The end of the backup's folder name, after its UTC stamp.
const BACKUP_KIND: &str = "new-land";

/// The version of the generator that makes the land nobody went to, from the record `text` of
/// `world_meta`: the one that made the world without a record.
pub(super) fn land_version(text: Option<&str>, made_by: u32) -> Result<u32, DbError> {
    let Some(text) = text else {
        return Ok(made_by);
    };
    // Guessing would change the land without asking.
    text.parse().map_err(|_| DbError::Corrupt {
        table: "world_meta",
        detail: format!("land_version is {text:?}, not a version"),
    })
}

/// What a world list shows of a world whose land another version of the generator made.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct NewLand {
    /// The version whose land it has.
    pub from: u32,
    /// What consents to backing the world up and going on with this build's land.
    pub token: ConsentToken,
}

/// Why a world whose land another version of the generator made did not open. Its chunks are
/// untouched in every case.
#[derive(Debug, thiserror::Error)]
pub enum NewLandError {
    #[error("{}", needs_consent(world, *from, token))]
    NeedsConsent {
        world: String,
        from: u32,
        token: ConsentToken,
    },
    #[error(
        "{}\nThe token given ({given}) is not this one: it was printed for another world or \
         another version.",
        needs_consent(world, *from, token)
    )]
    WrongToken {
        world: String,
        from: u32,
        token: ConsentToken,
        given: ConsentToken,
    },
    /// As for a repair of nothing: left in a service's command line, the option would consent
    /// unseen to the next version.
    #[error(
        "a token to go on with new land was given, but this build makes the land of world \
         {world:?} already: remove the --accept-new-land option"
    )]
    NothingNew { world: String },
    #[error("{0}")]
    Newer(Mismatch),
    #[error("backing up the world before it goes on with new land: {0}")]
    Backup(#[from] BackupError),
    #[error("{}: {source}", .path.display())]
    Database { path: PathBuf, source: DbError },
    /// Its `world.ron` cannot be read.
    #[error("{0}")]
    Unreadable(String),
}

/// Whether the world in folder `dir` goes on with this build only once a person agreed to its land.
/// Read-only, and blocking as every look at a closed world is.
pub fn new_land(dir: &Path) -> Result<Option<NewLand>, NewLandError> {
    let made_by = read_meta(dir)
        .map_err(NewLandError::Unreadable)?
        .worldgen_algorithm;
    let path = dir.join(DATABASE_FILE);
    let from = probe_version(&path, made_by).map_err(|source| at(dir, source))?;
    // A world without a database was never started.
    match from {
        None => Ok(None),
        Some(from) => Ok(changes(from)?.then(|| NewLand {
            from,
            token: ConsentToken::for_new_land(&folder_id(dir), from, GENERATOR_VERSION),
        })),
    }
}

/// The version that makes the land of the closed database at `path`; `None` when there is none yet.
fn probe_version(path: &Path, made_by: u32) -> Result<Option<u32>, DbError> {
    let Some(mut probe) = WorldProbe::open(path)? else {
        return Ok(None);
    };
    let text = probe.meta(MetaKey::LandVersion);
    probe.close()?;
    land_version(text?.as_deref(), made_by).map(Some)
}

/// Whether going on from the land of version `from` changes it; refused when that is a newer build's.
fn changes(from: u32) -> Result<bool, NewLandError> {
    if from > GENERATOR_VERSION {
        return Err(NewLandError::Newer(Mismatch::Algorithm { found: from }));
    }
    Ok(!SUPPORTED_GENERATOR_VERSIONS.contains(&from))
}

/// Before anything of `world` is generated: goes on with this build's land where nobody went, with the
/// `consent` of exactly that and after a verified backup (module doc). Nothing to do for a world whose
/// land this build makes.
pub fn accept_new_land(
    world: &mut LoadedWorld,
    consent: Option<&ConsentToken>,
) -> Result<(), NewLandError> {
    let from = world.report.land_version;
    let changes = changes(from)?;
    if !changes || world.report.created {
        if consent.is_some() {
            return Err(NewLandError::NothingNew {
                world: world.meta.name.clone(),
            });
        }
        return if changes { record(world) } else { Ok(()) };
    }
    let token = ConsentToken::for_new_land(&folder_id(&world.dir), from, GENERATOR_VERSION);
    let name = world.meta.name.clone();
    match consent {
        None => {
            return Err(NewLandError::NeedsConsent {
                world: name,
                from,
                token,
            });
        }
        Some(given) if *given != token => {
            return Err(NewLandError::WrongToken {
                world: name,
                from,
                token,
                given: given.clone(),
            });
        }
        Some(_) => {}
    }
    let backup = back_up_open_world(
        world,
        BACKUP_KIND,
        "land of another version of the generator from now on",
        (
            "versions",
            vec![from.to_string(), GENERATOR_VERSION.to_string()],
        ),
    )?;
    record(world)?;
    warn!(
        backup = %backup.folder.display(),
        from,
        to = GENERATOR_VERSION,
        "where nobody went, the land of this world is now made by another version of the generator, \
         as asked: the backup holds the world as it was"
    );
    Ok(())
}

fn record(world: &mut LoadedWorld) -> Result<(), NewLandError> {
    world
        .database
        .0
        .set_meta_blocking(MetaKey::LandVersion, GENERATOR_VERSION.to_string())
        .map_err(|source| at(&world.dir, source))?;
    world.report.land_version = GENERATOR_VERSION;
    Ok(())
}

fn at(dir: &Path, source: DbError) -> NewLandError {
    NewLandError::Database {
        path: dir.join(DATABASE_FILE),
        source,
    }
}

/// What a person reads: what changes, what does not, and the dedicated server's command.
fn needs_consent(world: &str, from: u32, token: &ConsentToken) -> String {
    format!(
        "world {world:?}: its land was made by version {from} of the world generator, this build has \
         version {GENERATOR_VERSION}. Everything players explored or built is kept. Where nobody went, \
         the land will be made by the new version: a seam may show where the two meet.\nTo go on, after \
         a backup of the world in its {BACKUPS_DIR} folder: start the dedicated server with \
         --accept-new-land={token}. Single player: play the world from the list, which asks first. To \
         keep all its land as it was, open it with the build that made it"
    )
}
