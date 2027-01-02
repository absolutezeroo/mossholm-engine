//! Kill points for the kill tests (step S4b-9b of `reports/Chunk persistence S4b.md`): named
//! places of a commit, a backup, or a world's creation or deletion where a test process can die
//! exactly, to check that what is left is whole whatever the moment (after a tick: a whole prefix
//! of the ticks).
//!
//! With the `failpoints` feature, `point` calls the hook a test installed with `set_hook` (the
//! kill test's child parks the writer there, for its parent to kill the process); without it,
//! `point` is an empty inline function and the hook does not exist. Nothing in the crate
//! panics or exits here (INV-03): what a point does is the test's code. The feature comes from
//! the dev-dependencies of this crate (on itself) and of the server: any cargo invocation that builds this crate's tests,
//! benches or examples has it for everything it builds (feature unification), so a
//! `cargo test --workspace` build of the binaries carries an empty hook nobody sets; a shipped
//! build (`cargo build -p game --profile dist`, without `--all-targets`) never has it.
//!
//! The points of a tick commit, in order (each reached once per attempt of a non-empty tick; only
//! a commit that failed for a passing reason has a second one):
//!
//! - [`TICK_EDITS_WRITTEN`]: inside the transaction, its new players, joins and journal rows
//!   written, no checkpoint yet;
//! - [`TICK_CHUNKS_WRITTEN`]: inside the transaction, everything but its item operations and
//!   player saves;
//! - [`TICK_ITEMS_WRITTEN`]: inside the transaction, its item operations written too, not its
//!   player saves;
//! - [`TICK_BEFORE_COMMIT`]: inside the transaction, everything written, before `COMMIT`;
//! - [`TICK_COMMITTED`]: after `COMMIT`, before the reply is sent.
//!
//! The points of a rewrite (ADR 0037's content removal), in order:
//!
//! - [`REWRITE_CHUNKS_WRITTEN`]: inside the transaction, its checkpoints written, not its
//!   `world_meta` changes;
//! - [`REWRITE_BEFORE_COMMIT`]: inside the transaction, everything written, before `COMMIT`;
//! - [`REWRITE_COMMITTED`]: after `COMMIT`, before the reply is sent.
//!
//! The points of each step of the end of a realm (ADR 0109), in order:
//!
//! - [`ENDING_BEFORE_COMMIT`]: inside the transaction, everything of the step written, before `COMMIT`;
//! - [`ENDING_COMMITTED`]: after `COMMIT`, before the reply is sent.
//!
//! The points of a world's backup, in order:
//!
//! - [`BACKUP_COPIED`]: the database copied into the `.tmp` folder, neither checked nor synced;
//! - [`BACKUP_WRITTEN`]: everything in the `.tmp` folder, checked and synced;
//! - [`BACKUP_RENAMED`]: the folder renamed, so complete.
//!
//! The server's world store names its own (creation and deletion, `world/store.rs` there). A
//! migration needs none: SQLite's commit hook stops at each of its commits
//! (`database/upgrade_tests.rs`).

/// Inside a tick's transaction: its new players, joins and journal rows written, no
/// checkpoint yet.
pub const TICK_EDITS_WRITTEN: &str = "tick.edits_written";
/// Inside a tick's transaction: its new players, joins, journal rows and checkpoints
/// written, not its item operations nor its player saves.
pub const TICK_CHUNKS_WRITTEN: &str = "tick.chunks_written";
/// Inside a tick's transaction: its item operations written, not its player saves.
pub const TICK_ITEMS_WRITTEN: &str = "tick.items_written";
/// Inside a tick's transaction: everything written, before `COMMIT`.
pub const TICK_BEFORE_COMMIT: &str = "tick.before_commit";
/// After a tick's `COMMIT`, before its reply is sent.
pub const TICK_COMMITTED: &str = "tick.committed";
/// Inside a rewrite's transaction: its checkpoints written, not its `world_meta` changes.
pub const REWRITE_CHUNKS_WRITTEN: &str = "rewrite.chunks_written";
/// Inside a rewrite's transaction: everything written, before `COMMIT`.
pub const REWRITE_BEFORE_COMMIT: &str = "rewrite.before_commit";
/// After a rewrite's `COMMIT`, before its reply is sent.
pub const REWRITE_COMMITTED: &str = "rewrite.committed";
/// Inside the transaction of a step of a realm's end: everything written, before `COMMIT`.
pub const ENDING_BEFORE_COMMIT: &str = "ending.before_commit";
/// After the `COMMIT` of a step of a realm's end, before its reply is sent.
pub const ENDING_COMMITTED: &str = "ending.committed";
/// The world's database copied into the backup's `.tmp` folder, neither checked nor synced.
pub const BACKUP_COPIED: &str = "backup.copied";
/// Everything in the backup's `.tmp` folder, checked and synced, not renamed.
pub const BACKUP_WRITTEN: &str = "backup.written";
/// The backup's folder renamed.
pub const BACKUP_RENAMED: &str = "backup.renamed";

#[cfg(feature = "failpoints")]
type Hook = Box<dyn Fn(&'static str) + Send + Sync>;

#[cfg(feature = "failpoints")]
static HOOK: std::sync::OnceLock<Hook> = std::sync::OnceLock::new();

/// Installs the hook every [`point`] calls with its name, for the whole process. Returns
/// `false` if one was installed already (it stays).
#[cfg(feature = "failpoints")]
pub fn set_hook(hook: impl Fn(&'static str) + Send + Sync + 'static) -> bool {
    HOOK.set(Box::new(hook)).is_ok()
}

/// Kill point `name`: calls the hook, if any.
#[cfg(feature = "failpoints")]
pub fn point(name: &'static str) {
    if let Some(hook) = HOOK.get() {
        hook(name);
    }
}

/// Kill point `name`: nothing, without the `failpoints` feature.
#[cfg(not(feature = "failpoints"))]
#[inline(always)]
pub fn point(_name: &'static str) {}
