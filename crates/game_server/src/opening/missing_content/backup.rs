//! The backup taken before a removal: its folder's name and its manifest.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use game_content::missing::MissingBlock;
use game_persistence::{Backup, BackupCounts, BackupError, DbError, TMP_SUFFIX, WorldProbe};
use game_voxel::chunk::CHUNK_FORMAT_VERSION;

use crate::opening::LoadedWorld;
use crate::world::folder::WORLD_FILE;
use crate::world::{DATABASE_FILE, utc_now};

/// The folder of a world's backups, inside the world's folder (it travels with the world and
/// sits on its volume, so a backup's final rename is atomic).
pub const BACKUPS_DIR: &str = "backups";

/// What a backup's folder holds beside its database and its `world.ron`: [`manifest`].
pub(in crate::opening) const BACKUP_MANIFEST: &str = "backup.ron";

/// The end of a removal backup's folder name, after its UTC stamp.
pub(super) const BACKUP_KIND: &str = "missing-content";

/// The world's folder id (`worlds_dir/<id>`): what a consent token is bound to.
pub(in crate::opening) fn folder_id(dir: &Path) -> String {
    dir.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// `base`, or `base-2`, `base-3`... the first name no backup folder (finished or not) has: two
/// removals within one second never collide.
pub(in crate::opening) fn free_name(backups: &Path, base: &str) -> String {
    let taken = |name: &str| {
        backups.join(name).exists() || backups.join(format!("{name}{TMP_SUFFIX}")).exists()
    };
    let mut name = base.to_owned();
    let mut suffix = 2u32;
    while taken(&name) {
        name = format!("{base}-{suffix}");
        suffix = suffix.saturating_add(1);
    }
    name
}

/// `20261219-153000` from `2026-12-19T15:30:00Z`.
pub(in crate::opening) fn stamp(utc: &str) -> String {
    let digits: String = utc.chars().filter(char::is_ascii_digit).collect();
    match (digits.get(..8), digits.get(8..)) {
        (Some(date), Some(time)) => format!("{date}-{time}"),
        _ => digits,
    }
}

/// A removed block in its backup's manifest.
pub(super) fn removed_row(block: &MissingBlock) -> String {
    format!("({}, {:?})", block.id.0, block.key)
}

/// A backup's [`BACKUP_MANIFEST`]: why it was made (`reason`), what is done to the world after
/// it (a field's name and its rows, RON values), and what it holds, for a person restoring it.
pub(in crate::opening) fn manifest(
    reason: &str,
    (field, rows): (&str, impl Iterator<Item = String>),
    counts: &BackupCounts,
) -> String {
    let mut text = String::from("// A backup of the world made before the change it names.\n(\n");
    let _ = writeln!(text, "    reason: {reason:?},");
    let _ = writeln!(text, "    made: {:?},", utc_now());
    let _ = writeln!(text, "    {field}: [");
    for row in rows {
        let _ = writeln!(text, "        {row},");
    }
    let _ = writeln!(text, "    ],");
    let rows: Vec<String> = counts
        .rows
        .iter()
        .map(|(table, rows)| format!("{table}: {rows}"))
        .collect();
    let _ = writeln!(text, "    rows: ({}),", rows.join(", "));
    let _ = writeln!(text, "    schema_version: {},", counts.schema_version);
    let _ = writeln!(text, "    chunk_format_version: {CHUNK_FORMAT_VERSION},");
    let _ = writeln!(text, "    build: {:?},", game_content::program_version());
    text.push_str(")\n");
    text
}

/// The verified backup of a world whose own database is open, in a folder named after `kind`: nothing
/// is written to it yet (the app does not run), and the backup refuses a world that changed meanwhile.
/// Its manifest says the `reason` and what is done to the world after it (a field's name and its rows).
pub(in crate::opening) fn back_up_open_world(
    world: &LoadedWorld,
    kind: &str,
    reason: &str,
    (field, rows): (&str, Vec<String>),
) -> Result<Backup, BackupError> {
    let world_file = world.dir.join(WORLD_FILE);
    let world_ron = fs::read(&world_file).map_err(|source| BackupError::Io {
        path: world_file,
        source,
    })?;
    let backups = world.dir.join(BACKUPS_DIR);
    let name = free_name(&backups, &format!("{}-{kind}", stamp(&utc_now())));
    // The database is open in this process: it is there, with its tables.
    let mut probe = WorldProbe::open(&world.dir.join(DATABASE_FILE))?.ok_or(DbError::Closed)?;
    probe.back_up(&backups, &name, |counts| {
        let text = manifest(reason, (field, rows.into_iter()), counts);
        vec![
            (WORLD_FILE.to_owned(), world_ron),
            (BACKUP_MANIFEST.to_owned(), text.into_bytes()),
        ]
    })
}
