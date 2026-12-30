//! Why a world with missing content does not open, and how its owner is asked for consent.

use std::fmt::Write as _;
use std::path::PathBuf;

use game_content::{
    blocks::BlockTableError,
    missing::{ConsentToken, MissingContent},
};
use game_persistence::{BackupError, DbError};

use super::BACKUPS_DIR;
use crate::opening::database::WorldDatabaseError;

/// How many missing blocks a message names before "and N more".
const NAMED_BLOCKS: usize = 8;

/// Why a world with missing content did not open. Nothing is written to it in any of these
/// cases but [`MissingContentError::Removal`], where the removal resumes at the next open, and
/// a [`MissingContentError::NeedsConsent`] after a resumed removal (the world was opened to
/// finish it: its new block rows and content hash are written, as at any open).
#[derive(Debug, thiserror::Error)]
pub enum MissingContentError {
    #[error("{}: {source}", .path.display())]
    Probe { path: PathBuf, source: DbError },
    #[error(
        "{}: {source}\nThe world's block table is damaged: restore a backup of the world",
        .path.display()
    )]
    Table {
        path: PathBuf,
        source: BlockTableError,
    },
    #[error(
        "{}: the world's {key} record is damaged ({detail}); restore a backup of the world",
        .path.display()
    )]
    Damaged {
        path: PathBuf,
        key: &'static str,
        detail: String,
    },
    #[error(
        "{}: the world's {key} record was written by a newer build of the game: open the \
         world with that build",
        .path.display()
    )]
    Newer { path: PathBuf, key: &'static str },
    #[error(
        "{}: written by a newer build of the game (schema {world}, this build {build}): open \
         the world with that build",
        .path.display()
    )]
    NewerSchema {
        path: PathBuf,
        world: i64,
        build: i64,
    },
    #[error(
        "a removal token was given, but nothing is missing from world {world:?}: remove the \
         --remove-missing-content option (left in place, it would consent again the day the \
         same blocks go missing)"
    )]
    NothingMissing { world: String },
    #[error("{}", needs_consent(world, missing, token))]
    NeedsConsent {
        world: String,
        missing: MissingContent,
        token: ConsentToken,
    },
    #[error(
        "{}\nThe token given ({given}) is not this one: it was printed for another set of \
         blocks, another world, or before an earlier removal.",
        needs_consent(world, missing, token)
    )]
    WrongToken {
        world: String,
        missing: MissingContent,
        token: ConsentToken,
        given: ConsentToken,
    },
    #[error("backing up the world before removing its missing content: {0}")]
    Backup(#[from] BackupError),
    #[error(transparent)]
    Database(#[from] WorldDatabaseError),
    #[error(
        "{}: removing the missing content stopped ({detail}); it resumes at the next start",
        .path.display()
    )]
    Removal { path: PathBuf, detail: String },
}

impl MissingContentError {
    /// The missing content and the token that consents to removing it, when consent is what
    /// the world needs.
    #[must_use]
    pub fn needs_consent_for(&self) -> Option<(&MissingContent, &ConsentToken)> {
        match self {
            Self::NeedsConsent { missing, token, .. } | Self::WrongToken { missing, token, .. } => {
                Some((missing, token))
            }
            _ => None,
        }
    }
}

/// What a person reads when a world needs consent: the packs, a few blocks, the consequence,
/// and the dedicated server's command.
fn needs_consent(world: &str, missing: &MissingContent, token: &ConsentToken) -> String {
    let packs: Vec<String> = missing
        .packs()
        .into_iter()
        .map(|(pack, blocks)| format!("{pack} ({blocks})"))
        .collect();
    let names = missing.block_names();
    let shown: Vec<&str> = names.iter().copied().take(NAMED_BLOCKS).collect();
    let more = names.len().saturating_sub(NAMED_BLOCKS);
    let mut text = format!(
        "world {world:?} holds blocks no loaded pack defines: from {}: {}",
        packs.join(", "),
        shown.join(", ")
    );
    if more > 0 {
        let _ = write!(text, " and {more} more");
    }
    let _ = write!(
        text,
        ".\nEnable those packs and start again, or remove the blocks: they become air (what \
         stood on them falls), after a backup of the world in its {BACKUPS_DIR} folder.\n\
         Dedicated server: start it with \
         --remove-missing-content={token}"
    );
    text
}
