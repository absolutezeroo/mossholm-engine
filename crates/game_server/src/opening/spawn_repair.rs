//! A world whose saved chunks around the spawn point cannot be read (ADR 0037, amendment of
//! 2026-12-23). The spawn area is made whole before anyone plays ([`crate::world::spawn`]), so one
//! damaged chunk of it keeps the world closed; elsewhere it would be quarantined, but here every
//! player who appears next to it would stay frozen at the edge of a hole. The way out is a
//! person's: restore a backup, or have those chunks generated again.
//!
//! [`repair_spawn`] works as the removal of missing content does: it refuses without the consent
//! token of exactly those chunks ([`ConsentToken::for_chunks`]), backs the world up and checks
//! the backup, then deletes the chunks and counts the repair in one transaction; the spawn area,
//! made again, generates what was never saved. What it refused is kept in `world_meta`
//! (`chunk_repairs`), so the single player's world list, which never looks at the chunks, can
//! offer the repair ([`damaged_spawn`]); a start that reads every chunk forgets it
//! ([`spawn_is_readable`]). Start-up only: blocking calls before the app runs (INV-09).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use bevy::log::{info, warn};
use game_content::missing::ConsentToken;
use game_persistence::{
    BackupError, ChunkKey, DbError, HOW_TO_RESTORE, MetaChange, MetaKey, Request, Rewrite,
    peek_meta,
};
use game_voxel::ChunkPos;
use serde::{Deserialize, Serialize};

use crate::opening::database::LoadedWorld;
use crate::opening::missing_content::{BACKUPS_DIR, back_up_open_world, folder_id};
use crate::world::DATABASE_FILE;
use crate::world::acquire::UnreadableChunk;
use crate::world::spawn::unreadable_text;

#[cfg(test)]
mod tests;

/// The end of a repair backup's folder name, after its UTC stamp.
const BACKUP_KIND: &str = "spawn-repair";

/// What `world_meta`'s `chunk_repairs` holds (JSON).
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
struct Repairs {
    /// Repairs the world accepted: part of every token, so a token never consents twice.
    repairs: u64,
    /// The chunks the last start could not read; none once a start read them all.
    unreadable: BTreeSet<ChunkPos>,
}

impl Repairs {
    /// The record's text read. One that is damaged counts as none: it only says what to offer,
    /// and refusing the world for it would close the way it opens.
    fn parse(text: Option<&str>) -> Self {
        text.map_or_else(Self::default, |text| {
            serde_json::from_str(text).unwrap_or_else(|error| {
                warn!(%error, "the world's record of its repaired chunks is damaged: ignored");
                Self::default()
            })
        })
    }

    fn change(&self) -> MetaChange {
        MetaChange {
            key: MetaKey::ChunkRepairs,
            // A struct of numbers always serializes.
            value: serde_json::to_string(self).ok(),
        }
    }

    /// The token that consents to repairing what the last start could not read.
    fn token(&self, dir: &Path) -> ConsentToken {
        ConsentToken::for_chunks(&folder_id(dir), self.repairs, &self.unreadable)
    }
}

/// What a world list shows of a world whose last start could not read its spawn area.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DamagedSpawn {
    /// How many chunks could not be read.
    pub chunks: usize,
    /// What consents to backing the world up and generating them again.
    pub token: ConsentToken,
}

/// Whether the last start of the world in folder `dir` stopped at chunks it could not read.
/// Read-only, and blocking as every look at a closed world is.
pub fn damaged_spawn(dir: &Path) -> Result<Option<DamagedSpawn>, DbError> {
    let text = peek_meta(&dir.join(DATABASE_FILE), MetaKey::ChunkRepairs)?;
    let record = Repairs::parse(text.as_deref());
    Ok((!record.unreadable.is_empty()).then(|| DamagedSpawn {
        chunks: record.unreadable.len(),
        token: record.token(dir),
    }))
}

/// Why a world whose spawn area cannot be read did not open. Its chunks are untouched in every
/// case.
#[derive(Debug, thiserror::Error)]
pub enum SpawnRepairError {
    #[error("{}", needs_consent(world, chunks, token))]
    NeedsConsent {
        world: String,
        chunks: Vec<(ChunkPos, UnreadableChunk)>,
        token: ConsentToken,
    },
    #[error(
        "{}\nThe token given ({given}) is not this one: it was printed for other chunks, another \
         world, or before an earlier repair.",
        needs_consent(world, chunks, token)
    )]
    WrongToken {
        world: String,
        chunks: Vec<(ChunkPos, UnreadableChunk)>,
        token: ConsentToken,
        given: ConsentToken,
    },
    /// As for a removal with nothing missing: left in a service's command line, the option would
    /// consent unseen the day a chunk is damaged.
    #[error(
        "a token to generate chunks again was given, but every chunk around the spawn point of \
         world {world:?} can be read: remove the --regenerate-spawn-chunks option"
    )]
    NothingToRepair { world: String },
    #[error("backing up the world before its spawn chunks are generated again: {0}")]
    Backup(#[from] BackupError),
    #[error("{}: {source}", .path.display())]
    Database { path: PathBuf, source: DbError },
}

/// Makes the unreadable `chunks` of the spawn area ones the world never saved, with the
/// `consent` of exactly them and after a verified backup (module doc); the caller then makes the
/// area again. Refused, it keeps them for the world list.
pub(crate) fn repair_spawn(
    world: &mut LoadedWorld,
    chunks: Vec<(ChunkPos, UnreadableChunk)>,
    consent: Option<&ConsentToken>,
) -> Result<(), SpawnRepairError> {
    let known = read(world)?;
    let record = Repairs {
        repairs: known.repairs,
        unreadable: chunks.iter().map(|&(pos, _)| pos).collect(),
    };
    if record != known
        && let Err(error) = write(world, Vec::new(), &record)
    {
        // The person still reads the reason and the token below.
        warn!(%error, "the world list will not offer the repair of this world");
    }
    let token = record.token(&world.dir);
    let name = world.meta.name.clone();
    match consent {
        None => {
            return Err(SpawnRepairError::NeedsConsent {
                world: name,
                chunks,
                token,
            });
        }
        Some(given) if *given != token => {
            return Err(SpawnRepairError::WrongToken {
                world: name,
                chunks,
                token,
                given: given.clone(),
            });
        }
        Some(_) => {}
    }
    let rows = record
        .unreadable
        .iter()
        .map(|pos| format!("({}, {}, {})", pos.x, pos.y, pos.z))
        .collect();
    let backup = back_up_open_world(
        world,
        BACKUP_KIND,
        "unreadable spawn chunks generated again",
        ("chunks", rows),
    )?;
    let forgotten = record
        .unreadable
        .iter()
        .filter_map(|&pos| ChunkKey::main(pos))
        .collect();
    let repaired = Repairs {
        repairs: record.repairs.saturating_add(1),
        unreadable: BTreeSet::new(),
    };
    write(world, forgotten, &repaired)?;
    warn!(
        backup = %backup.folder.display(),
        "{}; generated again, as asked: the backup holds the world as it was",
        unreadable_text(&chunks)
    );
    Ok(())
}

/// After a start that read the whole spawn area: the world list offers no repair any more, and
/// a `consent` nothing needed is refused. Not one that was right until this start (a pack put
/// back made the chunks readable again after the list offered the repair): the person who gave
/// it wants to play, and it consents to nothing any more.
pub(crate) fn spawn_is_readable(
    world: &mut LoadedWorld,
    consent: Option<&ConsentToken>,
) -> Result<(), SpawnRepairError> {
    let record = read(world)?;
    let offered = !record.unreadable.is_empty();
    let was_right = offered && consent == Some(&record.token(&world.dir));
    if offered {
        info!("the chunks around the spawn point an earlier start could not read can be read");
        write(
            world,
            Vec::new(),
            &Repairs {
                unreadable: BTreeSet::new(),
                ..record
            },
        )?;
    }
    match consent {
        Some(_) if !was_right => Err(SpawnRepairError::NothingToRepair {
            world: world.meta.name.clone(),
        }),
        _ => Ok(()),
    }
}

fn read(world: &mut LoadedWorld) -> Result<Repairs, SpawnRepairError> {
    let text = world
        .database
        .0
        .meta_blocking(MetaKey::ChunkRepairs)
        .map_err(|source| at_database(&world.dir, source))?;
    Ok(Repairs::parse(text.as_deref()))
}

/// Deletes the chunks `forgotten` and writes the record, in one transaction.
fn write(
    world: &mut LoadedWorld,
    forgotten: Vec<ChunkKey>,
    record: &Repairs,
) -> Result<(), SpawnRepairError> {
    let rewrite = Rewrite {
        forgotten,
        meta: vec![record.change()],
        ..Rewrite::default()
    };
    match world.database.0.call_blocking(Request::Rewrite(rewrite)) {
        Ok(_) => Ok(()),
        Err(source) => Err(at_database(&world.dir, source)),
    }
}

fn at_database(dir: &Path, source: DbError) -> SpawnRepairError {
    SpawnRepairError::Database {
        path: dir.join(DATABASE_FILE),
        source,
    }
}

/// What a person reads: what is damaged, the ways out (the one that loses nothing first), and the
/// dedicated server's command.
fn needs_consent(
    world: &str,
    chunks: &[(ChunkPos, UnreadableChunk)],
    token: &ConsentToken,
) -> String {
    // The rows were read, and the content refuses what they hold: a file is not all there is to
    // suspect.
    let packs = if chunks.iter().any(|(_, why)| why.may_be_the_content()) {
        "If a pack was changed since the world was last played, put its earlier version back: \
         nothing is lost.\n"
    } else {
        ""
    };
    format!(
        "world {world:?}: {}.\n{packs}If you have a backup of the world from before the damage: \
         {HOW_TO_RESTORE}.\nOr have these chunks generated again: what was built in them is \
         lost, after a backup of the world as it is in its {BACKUPS_DIR} folder. Dedicated \
         server: start it with --regenerate-spawn-chunks={token}. Single player: play the world \
         from the list, which asks first",
        unreadable_text(chunks)
    )
}
