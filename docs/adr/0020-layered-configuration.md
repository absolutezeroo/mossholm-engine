---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted
date: 2026-12-08
decision-makers: project owner
consulted: research agents (reports/Configuration system.md)
---

# ADR-0020: Layered configuration in RON: server file, world settings locked at creation, client file

## Context and problem statement

Only environment variables are configurable today (`VOXEL_SERVER_ADDR`, `VOXEL_SEED`, `VOXEL_WORLD_RADIUS`, `VOXEL_NETCODE_KEY`, `VOXEL_ALLOW_LAN`, `VOXEL_CONTENT_DIR`, `VOXEL_CLIENT_ID`); about 90 other tunables are `const` values in the code (inventory: `research_notes/Configuration system/tunables_inventory.md`). The project rule is that every tunable lives in a validated file, with environment variables only as overrides. Chunk streaming (S2/S3), the integrated server (ADR 0018) and the coming settings menu all need a decision now: which scopes exist, which file holds what, in which order sources override each other, what happens on an invalid file, and where secrets live. `VOXEL_SERVER_ADDR` already means "bind" on the server and "connect to" on the client, which collides in the integrated `game` binary.

## Decision drivers

- Fail loudly: an invalid server or world setting must stop the start with every error listed, never fall back silently.
- One format and one error reporting path, with line and column, as for content packs.
- A world never changes generation behind the player's back: what shaped it is stored with it.
- Client prediction must never diverge from the server because of a setting.
- Secrets never in a config file, never in a log.

## Considered options

1. **Keep environment variables and constants.** No work, but no validation, no documentation, no world locking.
2. **A layering crate** (`figment` 0.10.19, `config` 0.15.27, `confique` 0.5.0; versions verified on crates.io on 2026-12-08). `figment` has no RON provider and no release since 2024-05; `config` addresses values by loose string paths; `confique` is typed but reads only TOML/YAML/JSON5; all of them merge before deserializing and lose the file position of errors.
3. **In-house layers on `ron` 0.12.3** (already a workspace dependency): each source parsed into an all-optional layer struct, layers merged, one validator producing the typed configuration.
4. **Same as 3 with TOML** for server and client files (`toml` 1.2.3, `toml_edit` 0.25.21, verified 2026-12-08): editor schema validation and comment-preserving rewrites, at the cost of two formats in the project.

## Decision

Chosen option: **3, in-house layers on RON**, because it keeps one format and the line/column errors content packs already have, for very little code.

> Summary: in the context of a server, an integrated server and a client that must all be configurable, facing tunables scattered in constants and environment variables, we decided for four scopes of RON files merged as typed layers and validated once, to get explicit, documented, failing-fast configuration, accepting a small in-house merge layer and no editor schema for RON.

**Four scopes, never mixed:**

| Scope | File | Contents (examples) | Changed |
|---|---|---|---|
| Server | `server.ron` (path overridable by `VOXEL_SERVER_CONFIG`) | bind address, LAN flag, player cap, streaming radius/half-height cap and window, rate limits, client timeout, worldgen cache size, log level | restart; a few marked `runtime` later |
| World | `world.ron` inside the world directory, written once at creation | seed, world radius, snapshot of the effective `worldgen.ron` and its hash, worldgen algorithm version, content pack list and hash, spawn point, history of versions that opened it | **locked at creation** |
| Content | packs (`content/<pack>/*.ron`), already in place | blocks, `worldgen.ron` (gains `SURFACE_DEPTH`, `BEDROCK_LAYERS`, bedrock salt, the block names still in `game_worldgen` code), later simulation rules | per world |
| Client | `client.ron` in the user config directory, written by the game (amendment of 2026-12-09) | view distance (requested, capped by the server), sensitivity, zoom, keybindings, mesh budget, shadows, UI scale | in game |

**Precedence:** code defaults < file < environment variables < command line. Environment variables are an **allowlist**: one `VOXEL_*` variable per overridable field, parsed with the field's own type, its error naming the variable. Each value records its source, and the start-up log prints the effective configuration with sources (secrets excluded).

**Layers and validation:** each file is parsed with `ron` into a `*Layer` struct whose fields are all `Option`, with `#[serde(deny_unknown_fields)]`. Layers are merged, then **one** validation pass produces the typed config and collects **every** error (field path, file, line and column, or environment variable). Every field has a documented default, a range where it applies, and a scope (`world_creation`, `restart`, `runtime`). A commented default file is generated from the field docs (`cargo xtask config-template`, or on first start when the file is missing). Security checks (X1 exposure refusal, INV-20) run on the merged value, so no override can skip them.

**Versioning:** each file has a `version` field. Old versions are migrated by infallible functions chained version by version (Veloren's `EditableSetting` model), then rewritten atomically after keeping a `.bak` copy.

**Failure policy:** an invalid `server.ron` or `world.ron` stops the start with all errors. Starting an existing world with a different seed, radius or worldgen hash than its `world.ron` is an error (no silent regeneration). Only the client file recovers: a faulty value is reset to its default with a warning, and the file is rewritten.

**Secrets:** the netcode key is never in a config file. It comes from `VOXEL_NETCODE_KEY` or a file named by `VOXEL_NETCODE_KEY_FILE`; it is required on a dedicated server and generated per session in solo (ADR 0018). It is held in a `secrecy` type (`Debug` prints `[REDACTED]`), and a test checks that no config `Debug` output contains it. The seed is no longer logged at `info` level.

**Simulation rules are not settings.** The values client prediction depends on (player physics, edit cooldown, reach, eye height) are never a server-only setting. They are grouped in one `SimRules` value with a code default; making them pack data is a later step, sent as integers in the registry snapshot (ADR 0012) and covered by the content hash.

**Stay in code:** `MAX_CHUNK_PAYLOAD_LEN` (INV-19), the X1 exposure refusal, the dev key outside `dev`, protocol and format constants, `TICK_HZ`, the density lattice shape, and the hard ceilings that bound server work (a setting may lower them, never raise them).

**Address split:** `VOXEL_SERVER_ADDR` is replaced by `VOXEL_BIND_ADDR` (server) and `VOXEL_CONNECT_ADDR` (client); the old name is still read for one release with a deprecation warning.

**Amendment (2026-12-09, owner's decision, step C5): the client file is `client.ron`**, the pair of `server.ron` (not `settings.ron`, which reads like a generic name next to the per-scope ones).

- **Location:** `dirs::config_dir()` + `voxel-mmo/client.ron` (Windows `%APPDATA%\voxel-mmo\`, Linux `$XDG_CONFIG_HOME` or `~/.config/voxel-mmo/`, macOS `~/Library/Application Support/voxel-mmo/`), overridable with `VOXEL_CLIENT_CONFIG` (a path); `dirs` 7.0.0 (MIT OR Apache-2.0, 2026-09-05) over `directories` 6.0.0 (adds an organisation naming scheme and a `config` subfolder on Windows) and `etcetera` 0.11.0 (its default strategy uses the XDG layout on macOS); without a home folder, `client.ron` in the working directory with a warning. The standalone client and the `game` binary share the file.
- **Recovery:** the file is read as a generic `ron::Value` first (only a syntax error loses the whole file), then each known field is converted and range-checked on its own: a faulty value (wrong type, out of range, unknown preset) is reset to its code default and an unknown key dropped, each with a `warn!` naming the field and its `file:line:column`; the file is then rewritten atomically (temporary file in the same folder renamed over it), the previous one kept as `client.ron.bak`. A missing file is created. A file whose `version` is newer than the game's is read for the settings it knows and **never rewritten** (it would lose the newer ones). A byte order mark is ignored, `Some(x)` reads as `x` (values and sections), a read-only file is respected (one warning, never rewritten) and an unreadable path is never replaced. Environment variables are not recovered: an invalid one (an empty or non-Unicode path included) stops the start with every error listed, as on the server; when `VOXEL_CONNECT_ADDR` is set, the deprecated alias is not even parsed.
- **Written values:** the game writes only the values the file set; the others appear as commented defaults (`// radius: 48.0,`), so a later change of a code default still reaches the player, and an environment override is never saved. Comments of the player's own are lost on a rewrite (only then: a valid file is never rewritten).
- **Contents:** top-level `version`, `connect_addr` (`VOXEL_CONNECT_ADDR`, deprecated alias `VOXEL_SERVER_ADDR` with a warning), `view_distance` (chunks, 2 to 32, default 8; `VOXEL_VIEW_DISTANCE`), optional `content_dir` (`VOXEL_CONTENT_DIR`); one section per client settings resource (`debug`, `free_camera`, `meshing`, `grass`, `toon` as a preset name plus the outline toggle, `fly`, `remote`, read and rewritten by every build so a player build never drops it as unknown, applied only by `debug_remote` builds), each overriding the resource's code default. `VOXEL_CLIENT_ID` stays environment-only (an identity, not a preference). Key bindings, colours and graph scales stay code values for now.

### Consequences

- Positive: every tunable is documented in one place with its range and scope; worlds are reproducible; invalid configuration is reported at once, with positions; the integrated server and the dedicated server share one loading path.
- Negative: a small in-house merge layer to maintain; RON has no editor schema; the client file written back by the game loses hand-written comments (it regenerates its own from the field docs).
- For code and agents: new module (location decided in the implementation plan, likely a `config` folder in `game_content` for the shared layer helpers, the typed structs in each crate that owns them); `config.rs` in `game_server` rewritten on top of it; `game_worldgen/AGENTS.md` rule "constants in code" updated for the values moving to `worldgen.ron`; new INVARIANTS entry: "no tunable read from the environment outside the config layer".

### Confirmation

- Tests: precedence (default < file < env < CLI), every error collected with its position, unknown key refused, migration from each old version, world locking refusal, `Debug` without secret.
- `cargo xtask config-template --check` in CI: the committed default files match the generated ones.
- A grep check (xtask) that `std::env::var` appears only in the config layer.
- Reconsider if the merge layer grows beyond a few hundred lines, or if hot reload of many settings becomes necessary.

## Amendment (2026-12-10, step C2 delivered with step S4a-1 of `reports/Persistence.md`): `world.ron` is written once

- **World folder**: `<worlds_dir>/<world_name>/` (server settings `worlds_dir`, default `worlds` relative to the working directory, `VOXEL_WORLDS_DIR`; `world_name`, default `default`, `VOXEL_WORLD`, 1 to 32 of `a-z`, `0-9`, `_`, `-`, starting with a letter or a digit, never a Windows device name). The `game` binary will pass the player's data folder as its code default (`ServerConfig::default_worlds_dir`, which never beats a file or a variable). A folder without `world.ron` that holds anything but the lock and a leftover temporary file is refused, never turned into a world.
- **`world.ron` is written once**, at creation (temporary file, flushed, then renamed), and never rewritten on open: format version, name, creation date (UTC), seed, generator algorithm version (`game_worldgen::GENERATOR_VERSION`), a **verbatim text snapshot** of the pack's `worldgen.ron` and its hash (FNV-1a 64, written as `fnv1a64:` and 16 hex digits). The "history of versions that opened it" listed in the decision is **dropped from `world.ron`**: it would make the file change on every start; mutable world state (last played, opened by) goes to the world's database (step S4a-2). The pack list and content hash join `world.ron` with the content hash (ADR 0012); the spawn point stays computed from the generator (same seed and settings, same spot). World radius no longer exists (the world is generated on demand since step S3).
- **Open**: the world generates with its snapshot, never with the pack. The start is refused, with every reason listed, when `world.ron` has another format version, the snapshot does not match its hash (edited), the algorithm version is not one this build supports (`SUPPORTED_GENERATOR_VERSIONS`), or a seed **set** by `server.ron` or `VOXEL_SEED` differs from the world's (the code default is not a request). The server `seed` setting therefore means "seed of a new world"; the `server.ron` template describes it in its header without writing it (a written seed would be a request every existing world must match). The refusal names the requested seed only, never the world's (it reveals the whole world). To tune the generator, create a new world (`VOXEL_WORLD`). *Amended 2026-12-23:* a pack whose `worldgen.ron` changed no longer refuses the worlds made before (it did until then, though each world generates from its own copy): the world opens with its copy and the server logs that only new worlds get the change. A copy the build can no longer read (its format changed, a block it names is gone) is still refused.
- **`world.lock`**: an exclusive `File::try_lock` (std, stable since Rust 1.89) taken before `world.ron` is read and held by the server app (`WorldLock` resource) until it stops; a second process gets a clear error. The OS releases it if the process dies.

## Amendment (2026-12-23): a faulty `client.ron` is told, and kept as `client.ron.faulty`

The recovery above kept the faulty file as `client.ron.bak`, over the last good one, until the next session's first change replaced it; and it was told in the log only, which a player does not read: one forgotten comma looked like settings lost for no reason. The player's file is now kept beside the rewritten one as `client.ron.faulty`, which only another faulty file replaces, and the title names the settings back to their default (or says that the file cannot be read, and where). `client.ron.bak` stays what ADR 0048 makes of it, the file from before a session's first change.

## Amendment (2026-12-23): the default `content_dir` is beside the executable

`content_dir`'s code default was the `content/` folder of the repository the program was compiled from, by its absolute path: a built game or server started only on the machine that built it. The default is now `content/` beside the executable, then that repository's (`cargo run` and the tests, whose executable is in a build folder); found nowhere, the start is refused with every folder looked at (`game_content::config::DefaultContentDirs`, one rule for the server and the client). A file or `VOXEL_CONTENT_DIR` still wins. `docs/LAN.md` says how to put a built game on another machine.

## Amendment (2026-12-25): the player's folder is `mossholm`

The folder of `client.ron` and of the single-player worlds was `voxel-mmo`, a working name from before the game had one; it is now `mossholm`, in the same places (`crates/game_client/src/settings/player_folder.rs`). The owner's choice of the same day: what an older game left is taken over at the first start, and the old folder is not deleted. It is copied beside its new place and then renamed there at once, so that a stopped copy never passes for the player's folder; until it succeeds the game keeps using the old one, and no other game copies it meanwhile: what is played there would be lost to the player. The text the identity of a LAN guest is derived from (`game_persistence::player`) keeps the old name for ever: changing it would make every known guest a new player.

## Amendment (2026-12-25): a world of an older generator opens once a person agrees to its new land

A world records the version of the generator's code that made it, and a build only has its own: until now a correction of the generator closed every world made before it, for good (audit MONDE-03). The owner's choice, among keeping it closed, converting it and shipping the old generators: **it opens after consent**.

- **What is kept, what changes.** Every chunk a player went to is saved as it is, blocks and fluids, and stays. The land nobody went to is made by the build's generator from the world's own settings and seed. A seam may show where the two meet, underground too.
- **Asked first, as for missing content (ADR 0037).** Refused with a token bound to the world and to both versions; with it (the Solo screen's panel, or the dedicated server's `--accept-new-land=<token>`), a verified backup, then the version whose land the world goes on with is recorded in `world_meta` (`land_version`). `world.ron` is still written once: it keeps the version that made the world. Asked once for each new version, never for a world that was never started.
- **A newer land never opens in an older build**, whether it made the world or the world went on with it: that would be a second seam, with blocks the build may not know.
- **Its fluid is looked at** where chunks meet, for good (ADR 0047, amendment of the same day): neither generator knew what the other laid.
- **Known limits.**
  - *Explored, yet not saved*: a chunk whose first save had not left when the server was killed, or that found `max_unload_waits` others waiting, is new land. A normal stop saves those left, in what remains of its `shutdown_save_timeout_ms` once the world itself is saved.
  - *Seen from afar only*: never explored. The far view, and the light predicted under chunks not loaded, come from the new generator until the saved chunks arrive; what is dug under an old, unedited mountain not loaded above may keep a wrong surface in the far view until it is edited again.
  - *The spawn point* is computed from the generator: it may move by a little with the land.
  - *A build made before this amendment* knows nothing of `land_version`: it would go on with its own land beside the new one.
  - *A start refused after the consent* (chunks around the spawn point that cannot be read) leaves the world with its new version: the next start goes on; the backup is the way back.
- **What a version of the generator still owes.** `GENERATOR_VERSION` goes up with any change of what is generated, as before. An old algorithm kept behind a switch (`SUPPORTED_GENERATOR_VERSIONS`) opens its worlds without asking.

Rejected: **every old generator shipped** (each correction would keep its defect in the code for ever); **generating the whole world before the switch** (it has no end); **opening without asking** (a seam nobody chose).

## Pros and cons of the options

### 1. Keep environment variables and constants
- Pro: nothing to write.
- Con: no validation, no documentation, the world is not locked, tunables are invisible.

### 2. A layering crate
- Pro: maintained by others.
- Con: no RON support in the typed options, loss of error positions, `figment` unmaintained.

### 3. In-house layers on RON (chosen)
- Pro: one format, existing error reporting, no new dependency except `secrecy`.
- Con: code to maintain, no editor schema.

### 4. In-house layers with TOML for server and client
- Pro: editor validation (Taplo `#:schema`), comment-preserving rewrites (`toml_edit`).
- Con: two formats and two error paths in the project.

## Open points and references

- Hot reload is out of scope here; when needed, pin `notify-debouncer-full` 0.7.0 (the version Bevy 0.20 `file_watcher` uses), signal from the watcher, parse on a task pool, swap at a tick boundary, keep the old config on failure.
- The ranges of server settings are proposals until measured with bots.
- User config directory: `dirs` 7.0.0 (amendment of 2026-12-09).
- Sources: `reports/Configuration system.md`; Luanti `settingtypes.txt` and `map_settings_manager.cpp`; Minecraft `server.properties`, `level.dat`, `options.txt`; Veloren `settings/editable.rs`; Vintage Story world configuration; `ron` 0.12.3 errors; `secrecy` 0.10.3.

## Amendment of 2026-12-28: a name that may change, and copies

- **`world.ron` is still written once.** A name given to a world later goes in `world.name`, a file of its own beside it, that holds the name alone. It is shown and announced instead of the one of `world.ron`; missing, damaged or not a valid name, it is as if there were none. An older build ignores it.
- **The folder never changes its name**: it is what the world is, for its backups, the tokens of consent and a server's settings.
- **A world is copied by the server's code alone** (`world_store::copy`): the database as a backup is (`VACUUM INTO`, read back and counted), `world.ron` word for word and last, a marker `world.copying` until then. Its backups are not copied, and it asks its own consents again.

Details: `docs/specs/world-actions.md`.
