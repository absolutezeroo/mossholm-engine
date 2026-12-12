# Roadmap

The single list of what is done, what is open and in which order the rest comes. Detailed
plans stay in `reports/` (one per area, with step ids); this file only orders them. Update it
when a step finishes or the order changes (status, date, commit), in the same commit.

Rules of the road (the owner's, see `AGENTS.md`):
- **Foundations before gameplay**: server, network, world generation, persistence,
  synchronisation and mods come before gameplay features.
- **One phase at a time**, steps in order unless marked independent. A step is a branch with
  its tests and docs; a visual change waits for the owner's look before it counts as done.
- A big new module starts with research (skill `anthropic-skills:deep-research`), then a plan.

Status words: **done** (merged, checked), **built** (merged, tests pass, owner's visual or
measured check pending), **open** (planned, not started), **later**.

## Phase 0: what exists (2026-12-10)

| Area | Steps | Status |
|---|---|---|
| Workspace, crates, dependency rules, xtask, CI | ADR 0001.. | done |
| Network: lightyear, prediction, edits, content hash | N0 to N6 and N7's content hash (`reports/Network server and procedural generation.md`) | done; N7's pre-game handshake was folded into N8 and built there (done 2026-12-12) |
| Chunk streaming: interest, window, acks, async meshing, view distance (v7), zstd chunks (v8) | S1 to S5, ADR 0014 amendments, ADR 0005 note of 2026-12-10 | done |
| World generation: climate, splines, density, `worldgen.ron` | W0 to W4 | done |
| Content packs, block registry, block textures | A0 to A5, B0, B2 (`reports/Block system.md`) | done |
| Grass side overlay and soft terrain textures (grass top, dirt, sand; no random rotation on grass and sand) | ADR 0022 stage B, amendment of 2026-12-12; generators in `tools/terrain_textures/` | built (textures approved by the owner in Blockbench on 2026-12-12; in-game look pending); gravel not repainted yet (owner: later) |
| Configuration: `server.ron`, `world.ron`, `client.ron` | C1 to C5 (`reports/Configuration system.md`) | done |
| Integrated server (single player in one executable) | ADR 0018 | done |
| Debug tools: F3 chords and graphs, free camera, agent channel, server metrics | D1 to D4 (`reports/Debug tooling.md`) | done |
| Rendering performance | P0 to P5 done; P3, P6 and the view distance stages built, not measured | built |
| Toon look (terrain, characters), outlines | P7 | built (owner check of the characters) |
| Grass decoration (cards, blades, sections, G6 optimisations) | G0 to G6 | **removed 2026-12-11**: built ahead of the block system; plants come back as blocks (B1, then G4; `reports/Grass as plant blocks.md`); the blade renderer is in the git history up to 81627d3 |
| Characters step 1 (rigid parts on bones) | `reports/Optimized modular voxel characters.md` | done |
| Fly mode and fly speed | ADR 0026 | done |
| World folder, `world.ron`, `world.lock` | S4a-1 (`reports/Persistence.md`) | done |
| World database: SQLite writer thread, migrations, stable block id table, content hash | S4a-2 (merge 7e1b1fa) | done |
| `cargo xtask env-check`: environment read only by the config layers (INV-22) | C6 | done |

## Phase 1: close what is open (now)

Done on 2026-12-10: S4a-2 merged (7e1b1fa; a dropped `IntegratedServer` now joins its
thread before the world closes, bbea035), skills `toon-rendering` and `debug-running-game`
brought up to date, C6 (`cargo xtask env-check`, in `cargo xtask ci` and the GitHub CI's
`architecture` job), the French ADRs, reports and research notes translated to English and
renamed (4bb58c3, 4056922). What is left waits for the owner:

1. **Owner checks** (visual or measured, nothing to code unless they find something):
   characters' toon material, the view distance stages
   and P3/P6 with `cargo xtask fly-bench`.
2. **Stop requests by hand** (S4b-7/S4b-8; each should log "stop requested", "world saved",
   "world closed"): Ctrl+C and the console window's X on `game_server.exe` and on `game.exe`
   started from a console; closing a Windows Terminal tab; Task Manager "End task" on the
   game window (may kill without a save: note what happens); a network client
   (`game_client`) seeing the dedicated server stop at once over UDP; on Linux,
   `kill -TERM` and closing the terminal (`SIGHUP`).
3. **A flaky test, most likely explained** (2026-12-11): `game_server::connection`
   `edits_survive_restarts_in_the_spawn_area_and_beyond` timed out three times in full CI runs,
   always as the last test, when the machine got idle. The diagnosing wait showed the server
   refusing the second edit while the saves were fine. Most likely cause (consistent with every
   observation, not proven: `EditAck` carries no reason): the edit cooldown
   (`game_sim::EDIT_COOLDOWN_TICKS`, 6 ticks between two accepted edits), since the harness only
   waited for the first edit's save, which takes fewer steps when the writer answers fast.
   `break_and_save` now lets the cooldown pass and fails at once, with the server's answer, on a
   refused edit. If it recurs, look at the link's `EditLimiter` rejection counters.

## Phase 2: persistence (blocks everything that must survive a restart)

| Step | What | Depends on |
|---|---|---|
| S4b | Chunks, in branches (`reports/Chunk persistence S4b.md`, corrected by `reports/Chunk loads and server shutdown.md`; ADR 0006 amendment of 2026-12-10 "chunk persistence design"), in this order: **S4b-1** schema, `ChunkKey`, `ChunkBlob` (done 2026-12-10); **S4b-2** tick batch request, journal rows + checkpoints in one transaction (done 2026-12-11); **S4b-3** concurrent load queue, reader tasks with their own connections (done 2026-12-11; loads one chunk per request: batching waits for the S4b-10 bench); **S4b-7a** hand-written server loop (`game_server::run`) and bounded final save (done 2026-12-11); **S4b-7b** lightyear `Stop` inside a frame (clients told at once) and edits, streaming, generation and logins gated off while stopping (done 2026-12-11; over UDP, a manual check that a network client is told at once goes in S4b-8's checklist); **S4b-8** signals thread, tokio (done 2026-12-11; Ctrl+Break on `game_server.exe` checked end to end: saved, exit 0; twice: exit 130); **S4b-4** journal and pending-save map (done 2026-12-11: every edit journaled in its tick's transaction, a chunk's first checkpoint with its first edit, a full queue or a failed commit refuses edits; until S4b-5 loads chunks back, a new session regenerates them and the first edit overwrites the saved chunk: worlds saved in between are throwaway); S4b-5 load before generate, in branches (`reports/Chunk existence index.md`: no existence index, an acquire task per chunk): **S4b-5a** the load bench (done), **S4b-5b** per-request load replies (done 2026-12-11), **S4b-5c** the acquire task with the spawn area, quarantine and retries (done 2026-12-11: edits survive restarts; a chunk's journal bounded by `chunk_checkpoint_edits` across sessions; failed loads retried, streams rescanned), **S4b-5d** metrics and fill tests (done 2026-12-11: acceptance B measured in release at radius 32, 28,881 chunks: no database, new world and saved world all 453 ticks in 15.2 s, 100 % of acquires integrated in the next update, lookups mostly 1 to 5 ms; the fill is capped by `generation_tasks_per_tick`, so a saved world fills no faster than a new one: for S4b-10), **S4b-5e** the saved-world fixture and docs (done 2026-12-11: `prefill_world`, ADR 0006 amendment; acceptance C, 9 `fly-bench` runs in `research_notes/Chunk existence index/acceptance_c.md`: fill on a new world +0.1 %, on a saved world equal to the baseline, frame p95 +3 %; the saved world's server update phase +14 % (0.04 ms) and a `fly-bench` option that waits for the whole fill go to S4b-10); S4b-6 explored saves, checkpoint scheduler, unload after confirmation, in branches: **S4b-6a** the unconfirmed map (replaces the pending-save map: covers journal rows and a carried batch, cleared by the confirmation of the request carrying a chunk's latest save), the checkpoint scheduler (`world/save/schedule.rs`; `chunk_checkpoints_per_tick`, `chunk_checkpoint_age_ticks`, `max_journal_rows`; classes: unload wait, global journal cap, age, first saves; cost bounded by the budget through indexes; nothing optional while stopping or while more than one commit is unanswered), first saves of explored chunks, and the minimal unload gate (an idle chunk stays loaded until its saves are confirmed, at most `max_unload_waits` explored chunks held for their first save, the others unload unsaved; modified chunks still never unload) (done 2026-12-11); **S4b-6b** modified chunks unloadable once their edits are on disk (confirmed, with a checkpoint; never without a world database nor after a halt), leaving the modified set, so `max_modified_chunks` bounds the modified chunks in memory; `FinalSave` is the journal only, since S4b-6a (done 2026-12-11; the caps stay until S4b-9, then the quota should follow the player's resident chunks); **S4b-6c** lifecycle proptest against a fake writer (`src/world/tests/lifecycle.rs`: full queue and carried batches, failures with the writer's journal halt, unloads, reloads with the real `restore`) and an end-to-end headless test (a client edits, walks away past `retained`, the chunk unloads, the client comes back and gets the block at the same revision, then a later `BlockChanged`) (done 2026-12-11) (since the gate unloads only confirmed chunks, a confirmation needs no `rescan_generation`: the S4b-5c review's concern is met); S4b-9 kill tests, in branches: **S4b-9a** process kills at seeded moments (`game_persistence/tests/kill.rs`, re-exec harness, bursts and frequent WAL checkpoints, the world reopened as a restarted server does; oracle: integrity, no orphan journal row, loadable chunks, the model after N whole ticks with acknowledged <= N <= sent; 320 kills pass) (done 2026-12-11); **S4b-9b** exact kill points (`game_persistence::failpoints`, our own module instead of the `fail` crate: no dependency, no INV-03 exception; inside a tick's transaction, before its `COMMIT`, after it before the reply), deterministic where random kills are not; a moment between two of SQLite's own page writes stays out of reach of any Rust-side point (done 2026-12-11); then the modified-chunk caps can be raised and the quota follow the player; **S4b-10** measurements (done 2026-12-11, `research_notes/Chunk persistence S4b/s4b10_measurements.md`: 64 checkpoints a tick commit in 4.4 ms p50 under NORMAL, 11,300 checkpoints/s against 1,920 asked at most, still 3,200/s with 16 KiB random chunks; loads while writing +5 µs p50; a radius-32 fill costs 0.67 ms a tick on a new world with its first saves, 0.55 ms on a saved world: acceptance C's +14 % explained; real worlds about 1 MiB per 10,000 chunks; `chunk_checkpoints_per_tick` 64 and `shutdown_close_reserve_ms` 500 kept, no load batching). Also, from the S4a-2 review: treat `SendError::Closed` on `WorldDatabase::try_send` as "database lost" (the writer keeps a `replies` sender, so `drain_replies` never sees the channel close), and decide whether the content hash is stored before or after the server really started (today: at open) | S4a-2 |
| S4c | **Done 2026-12-12.** `PlayerId`, identity table, position / look / abilities loaded without blocking the tick, saved on leave and on an interval. Design `reports/Player persistence S4c.md`, its 13 decisions accepted on 2026-12-11 (ADR 0006 amendment "player persistence design", ADR 0018 and 0024 amendments, INV-28 and INV-29), in branches: **S4c-0** docs (done 2026-12-11); **S4c-1** types and migration (done 2026-12-11); **S4c-2** players in `TickBatch` (done 2026-12-11); **S4c-3** player loads on the reader lane (done 2026-12-11; for S4c-5, from its review: the load queue is shared with chunk acquires, so require `db_queue_capacity >= generation_max_tasks + max_players` and treat `TryLoadError::Full` as "retry next tick" inside `player_load_timeout_ms`; that timeout must also end a load left pending forever (every reader dead); a `Closed` answer is not a global halt while the writer still answers); **S4c-4** `HostLink` and identity resolution (done 2026-12-11); **S4c-5** sessions and joins, in three branches: **S4c-5a** player rows in the tick's batch with their confirmations, the `PlayerId` allocator from the database's floor (done 2026-12-11), **S4c-5b** sessions and the join state machine (done 2026-12-12), **S4c-5c** the modified-chunk quota keyed on `PlayerId` and the load queue's capacity (done 2026-12-12); **S4c-6** placement (done 2026-12-12); **S4c-7** saves (leave, interval, `FinalSave`) (done 2026-12-12); **S4c-8** flying restored on the client (done 2026-12-12: the server restores the mode and the input's fly bit at spawn, the client seeds its toggle); **S4c-9** end-to-end and crash coverage (done 2026-12-12: the kill test's workload and oracle carry players, checked at the same tick count as chunks, and a kill inside a tick carrying every kind of player row leaves none of them; the lifecycle proptest gains players; three server runs on one file bring a player back where it left; no `TICK_PLAYERS_WRITTEN` point was needed, `TICK_CHUNKS_WRITTEN` already sits between the checkpoints and the player saves) | S4a-2 |

## Phase 3: network hardening and content sync (before playing with others)

| Step | What | Depends on |
|---|---|---|
| N8 | **Done 2026-12-12.** The pre-game handshake left from N7 (`Session`, `Ready` before the player exists), then `RegistrySnapshot` + cache by content hash (C3/C4 of `reports/Modular content and voxel mods.md`): a network client uses the world's block ids, never its own pack's order. Plan: `reports/Registry sync N8.md`, its decisions D1 to D17 accepted on 2026-12-12 (ADR 0012 amendment of 2026-12-12), in branches: **N8-0** ADR amendment (done 2026-12-12); **N8-1** pure core (preimage, `build_snapshot`, `verify_snapshot`, caps) (done 2026-12-12; the two snapshot caps live in `game_voxel`, which both `game_content` and `game_protocol` may use); **N8-2** wire (pre-game messages, `PreGameChannel`, v9) (done 2026-12-12; for N8-3, from its review: drain the pre-game receivers every frame in every state, and never use `decompressed_len` before `verify_snapshot`; `fragment_caps()` waits for X1); **N8-3** server `Session` and the client shim (player created at `Ready`) (done 2026-12-12: `LinkPhase`, `ContentSnapshot` and `insert_world_registry`; single player goes through the handshake too; from its review, a link replicates only once its player exists: `ReplicationSender` moved from link creation to the player's spawn); **N8-4** server hardening (timeout, violations, `Refused`, two-client test) (done 2026-12-12: `pre_game_timeout_ms`, `pre_game_violation_limit`, a refused link quarantined (player despawned, no edits, stream or replication); the server cannot disconnect one client on lightyear 0.31.0, so the client disconnects itself; for X1: disconnect a refused link a few ticks after its `Refused` went out; for later: a join refused after `Ready` (`AlreadyOnline`, `Timeout`, `Corrupt`) sends no `Refused` yet, which needs new `RefusalReason` variants and a protocol bump); **N8-5** client loading state (`ClientPhase`, tolerant appearances), in two branches: **N8-5a** tolerant appearances (done 2026-12-12: `game_content::parse_core_appearances` and `PackAppearances::resolve`, layers from the files alone, so the texture array needs no registry), **N8-5b** `ClientPhase`, everything reading `Blocks` gated until it is installed, the client's pre-game timeout (done 2026-12-12: `LocalRegistry` installed as `Blocks` by the handshake, removed when leaving the game; `pre_game_timeout_ms` in `client.ron`); **N8-6** snapshot install, the local pack dropped in network play, in two branches: **N8-6a** the client requests, verifies and installs the server's registry, single player too (done 2026-12-12; test `clients_play_with_the_servers_ids`, the bug N8 exists for), **N8-6b** an id outside the snapshot disconnects, determinism from the same snapshot bytes (done 2026-12-12); **N8-7** disk cache: dropped for now (decision D2: droppable; a few KiB per join, and no game caches definitions), to come with the content-addressed asset cache of step C5, the protocol already allowing it (`RequestSnapshot`); **N8-8** docs and closure (done 2026-12-12) | S4a-2 |
| M0 | **First menu** (done 2026-12-12; asked by the owner on 2026-12-12: basic, but built properly from the start so no large refactor follows). Research `reports/First game menu M0.md`, its 16 decisions accepted on 2026-12-12 (new ADR 0028 for the client's app states and session lifecycle, ADR 0018 amendment of 2026-12-12 for the runtime server and LAN). Branches, each under about 400 lines and leaving `cargo run -p game` playable: **M0-0** ADRs (done 2026-12-12); **M0-1** `AppState` with `ClientPhase` as a sub-state of `Session` (behaviour unchanged) (done 2026-12-12); **M0-2** `SessionReset` and a new client entity per session (leave and rejoin in one process) (done 2026-12-12); **M0-3a** the integrated server's start moved into its thread with a progress channel, LAN-ready netcode server, start errors back to the title (done 2026-12-12); **M0-3b** runtime stop behind `Leaving` (poll the thread, no join on the main thread) (done 2026-12-12); **M0-4** UI kit (Bevy 0.20 widgets) and the title screen (done 2026-12-12: M0-4a kit, title, Solo and Quit; M0-4b `game/menu` and `cargo xtask menu-check`, the loop run on the real game); **M0-5** world store in `game_server` (list, create with a display name and a digit seed, delete refusing a locked world) (done 2026-12-12; the display name uses `world.ron`'s existing `name` field, so no format version 2); **M0-6** Solo screens (list, create, delete) and the per-user worlds folder (done 2026-12-12; run on the real game with `cargo xtask menu-check`); **M0-7** loading and "Saving world" screens (done 2026-12-12); **M0-8** pause menu and input gating (done 2026-12-12, written by a worktree agent, compiled and tested by the main session); **M0-9** Multiplayer screen (address, Join; `game` gains a `dev` feature; the standalone client starts at the title, auto-joins when `connect_addr` is set) (done 2026-12-12; the loading screen gained Cancel); **M0-10** docs closure (done 2026-12-12). Then LAN-1 to LAN-4 (row LAN) and P-1 (solo pause freezes the simulation) | N8 |
| N9 | Tests under `LinkConditionerConfig` (latency, jitter, loss): prediction converges, no edit lost. **Done 2026-12-11** (`game_client/src/net/tests/conditions.rs`: the conditioner works in wall-clock time and cannot be seeded, so conditioned steps are paced to one real tick and every bound holds for any draw; streaming under loss left out: too slow at real time) | — |
| X1 | **Security gate** (INV-20; from the S4c-5b review: every new `dev_client` id creates a permanent player row, so a LAN client cycling ids grows the player tables without bound: accounts, or a cap on creations per run, before anything past the LAN): lightyear 0.31.1 or a pinned git revision with the known fixes, fragment cap; required before any server is reachable beyond the local network | — |
| LAN | "Open to LAN" from the integrated server (ADR 0018, amendment of 2026-12-12; branches LAN-1 UDP endpoint with private-peer filter and link reaper (done 2026-12-12: LAN-1a `game_server::lan` with the guards, LAN-1b the pause menu's button, the server thread command and `LanGate`; a UDP guest proved with a test-made token), LAN-2 token service with access code and `lan_device` identity, LAN-3 multicast discovery with `socket2`, LAN-4 firewall texts; `reports/First game menu M0.md`). From the S4c-4 review: the ids the host hands out must exclude `LOCAL_CLIENT_ID` (a guest using it blocks the host's reconnection, `ClientIdInUse`); with `server_addr_check` on, the host's token names `IN_MEMORY_ADDR`, which must be in `additional_expected_addresses`; netcode despawns a link at disconnection, so a recreated host mirror must get `HostLink` again | N8, X1 for anything past the LAN |
| D5 | Command system and roles, true noclip (ADR + protocol bump) | — |

## Phase 4: the world

| Step | What | Depends on |
|---|---|---|
| W5 | First placed features: trees (`core:log`, `core:leaves`), hashed cells, deterministic priority | — |
| A6 | `core` embedded in the executable (owner's decision of 2026-12-12): our own assets and definitions are compiled in (`include_bytes!` / `include_str!`, or Bevy's embedded assets), never shipped as loose files and never sent over the network (each client has them); mod packs stay folders and override through the API with their own files. Required by the licences of third-party assets (PrimitiveTools, any bought vegetation cards): use only as an integrated, non-extractable part of a compiled build. Amends ADR 0011 (`core` read from `content/core/` today, embedded only under `test-support`) and ADR 0022 (appearance files); open point: a dev-only option that reads `content/core/` from disk so an asset change needs no rebuild | N8 |
| B1 | Block states as ids, behaviour composition (ADR) | — |
| B3 | Block shapes: boxes on a 1/16 grid, collision, selection, partial-face culling (ADR; new vertex layout) | B1 |
| B4 | Light: block light on the client, sky light from the server (ADR, protocol change) | B3 |
| Caves | A carving pass (widens the early-exit bounds, goldens) | — |
| P8 | Cave culling (useful once caves exist); far-field LOD (ADR: server heightfield tiles) | Caves |
| G4 | Plants as blocks: short grass, tall grass, ferns, flowers from the packs, placed by world generation, a render kind declared in their appearance (the blade renderer of the removed decoration as one kind), `replaceable` and `requires_support` from B1; ADR first (`reports/Grass as plant blocks.md`, its 14 open decisions; candidate plants and their tint preparation in `reports/Vegetation cards catalogue.md`; our own plant models, approved by the owner on 2026-12-12: `tools/plants/flora.py`, 75 real species and 6 harvested states (berry bushes need a picked block state), ocean algae need an underwater state; budgets and the six measurements to run in `reports/Plant model rendering budgets.md`; measure chunk sizes and a Bevy spike of 10k to 200k plants before accepting) | B1, A6 if it ships third-party cards |

## Phase 5: items and the first gameplay

| Step | What | Depends on |
|---|---|---|
| I0 | Item definitions, registry, block items, client snapshot; the six PrimitiveTools as data (`reports/Item system.md`) | N8 |
| I1 | Mining and tools: block `mining`, item `tool`, shared integer formula, crack overlay | I0 |
| I2 | Inventory persistence: item journal and ledger, one transaction per tick (INV-23 to 27) | S4b, S4c, I0 |
| I3 | Inventory protocol and `Ui` channel, slot intents, durability (ADR) | I2 |
| I4 | Inventory UI (bevy_ui), hotbar from the inventory | I3 |
| I5+ | Tags and recipes, loot tables, Wasm item hooks | I4, Phase 6 |
| B5 | Block entities: doors as states, signs, chests with sessions, furnace | I3 |
| Characters | Per-player colours (`MeshTag` + palette row), equipment parts with `hides`, held items on `item_r`/`item_l` | I0 for held items |

## Phase 6: mods

Wasm mods on the server (`reports/Modular content and voxel mods.md`, D1 to D5, ADR 0013):
wasmtime with fuel, commands through the existing validated paths, a small guest SDK and an
example mod. Shared predicted Wasm only if a real need appears.

## Later (measured need first)

8-byte vertices (P6 step 2), shadow cascade
tuning, animation LOD, skinned character bodies (characters step 2), network graph (F3+3).
