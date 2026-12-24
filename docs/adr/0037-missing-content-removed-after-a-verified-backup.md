---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted
date: 2026-12-19
decision-makers: the owner (accepted 2026-12-19)
consulted: research `reports/Missing content removal.md` (agents), the owner's audit V4 (V4-1)
---

# ADR-0037: Missing content is removed after a verified backup, with consent bound to what is removed

## Context and problem statement

A world keeps the blocks of a pack that is gone as named placeholders (ADR 0009): solid,
unbreakable, untouched, so putting the pack back restores them. The owner's audit V4 (V4-1)
showed the other side: a mixed cell (ADR 0036) whose half is a placeholder is no valid cell, so
its chunk is quarantined, and at the spawn the world does not start. Mods are coming (phase 6),
and a player who removes one, or forgets to enable it, must not be left with a world that does
not open or a world full of unbreakable placeholder cubes. On 2026-12-19 the owner decided:
missing blocks are removed, after a backup, and only with consent; "in case the person forgot
to enable the mod and opened their world, there is the backup".

## Decision drivers

- Never lose a build without a way back: a complete, verified backup before any write.
- Never remove by accident: consent from a person, for the exact content removed.
- A world always opens (or says exactly why not) once the player has chosen.
- The rules that keep ids stable (INV-16: rows never rewritten, ids never reused) stay.
- One code path for single player and the dedicated server; no cost in the tick (ADR 0029).

## Considered options

1. **Keep placeholders forever** (Luanti, Vintage Story, tModLoader): nothing is ever lost, but
   mixed cells still block their chunks, and removed content stays as unbreakable cubes.
2. **Remove silently at the next save** (NeoForge 1.21, Forge 1.20): no prompt, no backup;
   players lose builds when a mod is missing by mistake.
3. **Remove after a verified backup, with consent bound to what is removed** (Forge 1.12's
   design, with its sticky server flag fixed).

## Decision

Chosen option: **3**, the owner's decision of 2026-12-19.

- **Detection** at every world open, read-only, before anything is written: the world's block
  table resolved against the loaded content (`assign_block_ids`, pure) gives the placeholders;
  minus those already removed (a new `world_meta` key, `removed_blocks`) they are the **missing
  content**: a set of ids, with their names.
- **Consent**, for that exact set. Single player: the world list shows "Missing content: N
  blocks from <packs>"; Play opens a panel naming the packs and a few blocks, saying they become
  air and that a backup is made, with "Back up and remove" and "Cancel" (no "play anyway").
  Dedicated server: it refuses to start, lists the missing content and prints the one command
  that consents, `--remove-missing-content=<token>`, the token a short hash of the world's
  folder id, the number of removals it accepted so far and the sorted missing names (review of
  2026-12-19: bound to the set alone, a flag left in a service's command line consented again
  to the same set lost again, Forge 1.12's sticky flag). A token for another set, another
  world or an earlier removal is refused; with nothing missing it is refused too (the owner's
  decision of 2026-12-19 after review: ignored, a token left in a service's command line would
  consent again, unseen, the day the same blocks go missing), and the message asks to remove
  the option. The option is **an action, not a setting**: command line only, never in
  `server.ron` nor a `VOXEL_*` variable (so ADR 0020's layering does not apply), and a server
  never waits on a console prompt.
- **Backup** first, on a read-only connection, before the database is migrated or written:
  `VACUUM INTO` (pure SQL, no `unsafe`) into `<world>/backups/<UTC stamp>-missing-content.tmp/`
  with a copy of `world.ron` and a `backup.ron` manifest (reason, removed names and ids, row
  counts, versions); verified (`quick_check`, row counts, migration version), then renamed
  without `.tmp`. A folder without `.tmp` is always a complete, verified backup; a stale `.tmp`
  is deleted. Any failure aborts the open with nothing written. Removal backups are never
  pruned automatically.
- **Removal**: every missing block becomes air; in a mixed cell the other half stays (a missing
  first half lets the second become the single block, ADR 0036's normal form). Every affected
  chunk is replayed (checkpoint and journal), cleaned, normalized and written back as a
  checkpoint (which deletes its journal in the same transaction), with its revision advanced;
  never an in-place `UPDATE` of journal rows (it would leave invalid pairs). In batches bounded
  by bytes, each committed with a `world_meta` removal marker (the frozen set, the backup, a
  cursor); after a crash the next open resumes without asking again and without a new backup.
  The last batch removes the marker and adds the set to `removed_blocks`. An id of
  `removed_blocks` whose pack is back leaves the set at the next open (its cells were removed,
  nothing of it remains), so losing that pack again is missing content again, never unseen
  placeholders. Chunks without a
  missing id are never written. Unreadable chunks are reported and left as they are.
- **Ids**: the `block_names` rows stay (INV-16 unchanged): a removed id is never reused, and a
  pack that comes back gets its ids back, not its blocks.
- **Refused, never removed**: a world whose `world.ron` worldgen settings name a missing block
  (the generator needs it); the message names the block and its pack.
- **`cargo xtask world-check <world>`** (a `game_server` example, as `content-report`): the
  same detection plus a full read-only scan (cells and chunks per missing block, mixed cells
  with a missing half naming the cell and both keys, unreadable chunks, a pending marker, the
  backups), non-zero when action is needed; it never migrates and refuses an open world.

> Summary: in the context of packs and mods that come and go, facing worlds that no longer open
> or keep unbreakable placeholders, we choose to remove missing content after a verified backup
> and a consent bound to exactly what is removed, to keep every world openable and every
> removal reversible by its backup, accepting that a pack put back after a removal restores its
> ids but not its blocks.

### Consequences

- Positive: a world always opens or says why; a missing mod never costs a build without a
  backup; a forgotten server flag never removes another pack's content.
- Negative: removing then restoring a pack is no longer lossless once the removal is accepted
  (the backup is the way back); a full read and partial rewrite of the world at that open
  (minutes for a huge world, measured before shipping mods).
- Amends **ADR 0009** (its placeholder paragraph and "removing then putting back a pack is
  lossless": true until a removal is accepted), **ADR 0033** decision 3 (the table stays a
  record; restoring after a removal restores ids, not states) and **ADR 0036** (how a mixed cell
  loses a half). INV-16 is unchanged. The one-off rewrite is a maintenance pass confirmed by a
  person before the tick, not a sweep (INV-30 and ADR 0029 unchanged).
- Code: `game_voxel` (remove ids from a chunk's two layers, normalized), `game_content` (the
  missing-content summary and its token), `game_persistence` (a backup module, read-only
  peeks, a paged chunk-key read, a removal batch, `MetaKey`s `content_removal` and
  `removed_blocks`, kill tests), `game_server` (`world/missing_content.rs`, called by both
  binaries between `open_world` and `open_world_database`; the CLI option; the `world_check`
  example), `game_client` and `game` (the list status, the panel, `Progress` phases), `xtask`
  (`world-check`). Docs: GLOSSARY (missing content, content removal, world backup, removal
  marker), ROADMAP rows D05, D09 and V4-1, `game_persistence`'s AGENTS.md (backups).

### Confirmation

Tests written first (`reports/Missing content removal.md`, "Crash points"): a crash
during the backup leaves only a `.tmp` and an untouched world; a crash between batches resumes
without a second backup or prompt and ends equal to an uninterrupted run; a rerun is a no-op;
a mixed cell whose first, second or both halves are missing ends in its normal form; journal
rows are collapsed; a wrong or stale token is refused; a world open elsewhere is refused;
the characterisation test `restored_mixed_cell_when_one_material_is_missing` is replaced. On
the real binary, `cargo xtask menu-check` drives the panel. Called into question if a removal
on a world of 100,000 chunks takes more than a few minutes (bench with `prefill_world`), or if
players ask to keep placeholders instead (then a third button, never a silent default).

## Pros and cons of the options

### 1. Keep placeholders forever
- Pro: nothing ever lost, the pack restores everything.
- Con: mixed cells with a missing half still block their chunks (V4-1); worlds fill with
  unbreakable cubes; the owner refused it.

### 2. Remove silently
- Pro: simplest; the world always opens.
- Con: builds lost when a mod is merely forgotten, with no backup (NeoForge's complaints).

### 3. Remove after a verified backup, consent bound to the set
- Pro: always openable, always reversible by the backup, never by accident.
- Con: the most code (backup, resumable rewrite, a panel, a CLI option); a long first open
  after a removal.

## Open points and references

- Missing item types (ADR 0023) follow the same policy when items exist.
- Pairs invalid while both ids still exist (a slab type turned into another shape): reported by
  `world-check` only, out of scope here.
- A free-space check before the backup (needs `fs4`), else rely on `SQLITE_FULL`.
- Restoring a backup: manual steps documented now (close the game, move `world.sqlite`, `-wal` and
  `-shm` away together, copy the backup's `world.sqlite` in); a UI with D12/O04.
- Two SQLite behaviours to pin by tests: `VACUUM INTO ?` with a bound path through sqlx 0.9.1,
  and the backup's journal mode.
- Research `reports/Missing content removal.md` (Forge 1.12 `GameData`/`StartupQuery`,
  NeoForge, Luanti, Vintage Story, tModLoader, Factorio; SQLite `lang_vacuum.html`,
  `howtocorrupt.html`, `wal.html`); ADR 0009, 0020, 0029, 0033, 0036; INV-16, INV-22, INV-30.

## Amendment (2026-12-23): unreadable spawn chunks are repaired the same way (audit A10)

The spawn area is made whole before anyone plays, so one saved chunk of it that cannot be read
closed the world for good: "restore a backup of the world" was the only way out, and the game makes
no backup by itself. Such a world can now be repaired, by the rules of this ADR:

- **Refused first.** Every unreadable chunk of the area is found and named in one refusal, with a
  consent token: a hash of the world's folder id, the repairs accepted so far and exactly those
  chunks (its own domain: never the token of a removal). The refusal is kept in `world_meta`
  (`chunk_repairs`: the count and the chunks), which the single player's world list reads to show the
  world as damaged and to offer the repair in a panel; a start that reads the whole area clears it.
- **With that token** (the panel, or the dedicated server's `--regenerate-spawn-chunks=<token>`): a
  verified backup in the world's `backups` folder, then the chunks with their journal, their sky
  and what time was making of their blocks are deleted and the repair counted in one transaction, and the area is made again: they are
  generated from the world's seed. A crash before the transaction leaves the world refused as
  before (with one backup more), a crash after it leaves it repaired: no marker is needed.
- A token given to a world whose area can be read is refused, as for a removal, unless the list was
  still offering it: a pack put back made the chunks readable again, and nothing is repaired.
- The refusal and the panel first name the ways that lose nothing: the packs' earlier version, when
  the content may be why the chunks cannot be read, and a backup, which never goes beside the old
  database's `-wal` file (`game_persistence::HOW_TO_RESTORE`).

Rejected: **the quarantine used everywhere else** (the chunk left out, the world opened). At the
spawn it only moves the problem: a new player whose own chunk is missing waits for it for ever
(`session/placement.rs`), and clients never mesh a chunk beside a missing one, so the place everyone
arrives at would be a hole. **Generating over it without asking**: it loses what was built there, and
a build that will read the chunk later (a newer version, a pack put back) could no longer do so.
Chunks away from the spawn stay quarantined and untouched.
