---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2026-12-23)
date: 2026-12-12
decision-makers: the owner
consulted: research agents (reports/Server load testing with bots.md)
---

<!-- Template inspired by MADR 4.0 (translated). Create an ADR: `bash .agents/skills/write-adr/scripts/new-adr.sh "Title"`.
Keep it to 1 or 2 pages. An accepted ADR is not rewritten: it is superseded by a new one. -->

# ADR-0030: Load-test bots in a `game_bots` crate, measured through server tick histograms

## Context and problem statement

ADR 0029 sets the target to 100 players with ease and 1000 as the goal, and makes a load test with bots its confirmation. Nothing can run it today: `MAX_PLAYERS` is 16 and no file may raise a code ceiling (ADR 0020); the dedicated server publishes no metrics (only slow-tick logs); no harness runs more than two clients. The research (`reports/Server load testing with bots.md`) found that lightyear 0.31.0 refuses several connected clients in one App (`NetworkTopology::Invalid(MultipleConnectedClients)`: time sync, input sending and prediction stop), and that no published measurement of lightyear or bevy_replicon exists past 20 clients. The question: where the bots live, how they connect, how the server's player ceiling is lifted for a test without changing the shipped game, and how the server measures itself.

## Decision drivers

- Representative load: bots must cost the server what a real client costs (handshake, replication, inputs, chunk streaming, edits).
- The shipped game must not change: default and ceiling of `max_players` stay 16 until the results justify more (ADR 0029).
- The repository's rules: dependency layering (`cargo xtask deps-check`), ADR 0020 layering, nothing blocking in the tick (INV-09), no `unsafe` (INV-04), no server beyond the LAN before X1 (INV-20).
- Trustworthy numbers: distributions rather than averages, the tick's lateness as well as its work, bot cost separated from server cost on one machine.

## Considered options

1. **Bot location**: (a) a new `game_bots` crate (lib + bin); (b) a `headless-bot` feature of `game_client`.
2. **Bot shape**: (a) one minimal headless App per bot, many Apps per process on a few threads, real UDP for capacity runs and crossbeam for correctness tests; (b) several lightyear clients in one App; (c) a raw protocol client without Bevy.
3. **Player ceiling**: (a) a second ceiling exposed only by a non-default `load_test` cargo feature of `game_server`; (b) raise `MAX_PLAYERS` itself; (c) a separate load-test server binary.
4. **Metrics export**: (a) a default-off file setting of the shipped server (JSONL); (b) only behind the `load_test` feature.
5. **Process memory**: (a) `sysinfo`, already in the tree (0.39.6 through `bevy_diagnostic`); (b) `memory-stats` 1.2.0; (c) `windows-sys` calls.

## Decision

Chosen: **1a, 2a, 3a, 4a, 5a** (owner's choices of 2026-12-12; 5 corrected from `windows-sys`, see below).

- **`game_bots` crate** (lib + bin). May depend on `game_voxel`, `game_protocol`, `game_content`, `game_sim`, `game_net`: `game_client`'s layer without rendering. Forbidden: `game_client` (it meshes every chunk), `game_server` and `game_persistence` as normal dependencies, `game_worldgen`, rendering crates (`wgpu`, `bevy_render`). A documented dev-dependency exception `game_bots` → `game_server`, like `game_client`'s, lets its tests run the real server in process. Its `ALLOWED_DEPS` row, `DEV_DEP_EXCEPTIONS` entry, `FORBIDDEN_DEPS` row and `AGENTS.md` table row land with the crate (step LT-4), never before.
- **One bot = one minimal headless App** (`MinimalPlugins`, lightyear client plugins, `SimPlugin` as the client's prediction needs it, no rendering, no meshing); a runner steps many Apps on a few OS threads at 30 Hz and records its own lateness, and a run whose bots fall behind fails. Capacity runs use real UDP against the dedicated `game_server` in the `profiling` profile; in-process crossbeam is for correctness tests only. Each bot is a `dev_client` with a fixed id range per run, against a fresh copy of a pre-generated world (every new id is a permanent player row). Bots connect only on loopback or the private LAN (INV-20). A bot acks chunks by count without decoding them; it sends the inputs and edits its seeded behaviour profile (idle, crowd, spread, builder) asks for, within the server's rules.
- **Ceiling**: the shipped default and ceiling of `max_players` stay 16. A non-default `load_test` feature of `game_server` exposes a second, separately named ceiling (1,024 proposed). A file still never raises the ceiling in force (ADR 0020 unchanged): the feature selects which code ceiling is compiled. CI proves that the shipped binaries never enable it. A run's `server.ron` also raises `db_queue_capacity` past 896 players and sets `streaming_bytes_per_tick` to the per-client budget under test.
- **Server measurement**: `hdrhistogram` (7.6.0 on crates.io, added through `[workspace.dependencies]`) records every tick's work, each phase, the replication sub-phase, the period and the **lateness** (actual start minus scheduled start: a late tick delays the next ones, so work alone hides the delay). A default-off `server.ron` setting enables a JSONL sink: the tick hands its row to a bounded latest-wins mailbox, a writer thread writes (never blocking the tick: INV-09), with a run header, interval rows and plateau histograms. Added counters: the database writer's queue, join latency, refusals by reason, rejected inputs, per-link chunk bytes, process memory.
- **Memory** through `sysinfo` (the version already in the tree), directly or through Bevy's `SystemInformationDiagnosticsPlugin`; the exact counter (working set or private commit) is settled at step LT-2b. `windows-sys`, the first choice, is rejected: its functions are `unsafe` FFI calls, and INV-04 forbids `unsafe` in the workspace.
- **Orchestration**: `cargo xtask load-test` (std only) copies the world, writes the run's `server.ron`, starts the server and the bot processes pinned to disjoint cores, collects the JSONL and applies the pass rule.

> Summary: in the context of ADR 0029's 100/1000-player target, facing a server that cannot exceed 16 players nor measure itself and a network stack that allows one client per App, we choose a `game_bots` crate of one-App bots over UDP, a feature-gated test ceiling and tick histograms with lateness exported by a default-off JSONL sink, to turn the target into measured numbers without changing the shipped game, accepting one App per bot (bot CPU to measure) and a new crate.

### Consequences

- Positive: the first measurements of this stack past 20 clients; the server's tick, lateness, queues and memory become observable for every later optimisation (and for INV-09's planned check); the shipped game is unchanged.
- Negative: one App per bot costs CPU and memory that one machine may not afford at 1000 bots (measured, and a LAN machine used if needed); a new crate and a cargo feature to keep out of releases; the histograms and the sink cost a little on every tick (measured at 0 bots in LT-1).
- What changes for agents and the code: the plan's steps LT-0 to LT-8 (`docs/ROADMAP.md`); `game_bots` gets its `AGENTS.md` at LT-4; the `testing-strategy` skill describes the harness at LT-7.

### Amendment of 2026-12-23: one file per behaviour

A behaviour is a type with a pure `decide(seen, rng, act)` in its own file, and one line in an append-only list that makes its profile, its weight in the mix and its line in the template (step B3 of `docs/specs/ai-control-and-bots.md`). An enum made by a macro, not `Box<dyn>` or a registry: a behaviour missing somewhere does not compile, and the order of the random draws stays fixed. A profile that a `bots.ron` does not name is not played (it was an error), so that a new behaviour changes no recorded scenario. A golden test (`crates/game_bots/tests/decisions.rs`) holds the decisions of a seed.

Everything a behaviour sends goes through one type, which numbers it, holds back what is faster than the server's default limits and counts it by behaviour (step B4). Its parameters are a section of `bots.ron` (step B5). The history of load tests names a scenario by a key made from its resolved values, no longer by its file's name: an edited mix is another scenario.

A scenario may say what it must exercise (`requires` in `bots.ron`, step B6): counters of the server's rows or of the bots' actions, each with the least it must rise by while every bot plays, the warm-up left out. A run that misses one fails: good tick times prove nothing when the thing to measure never happened. The required counters are not part of the key: they judge a run, they do not change it.

A bot may run a server command (behaviour `commander`, step B7). When the command needs a right that players do not have, `cargo xtask load-test` gives it on the server's console, to those bots alone and by their player's number, in a throwaway world that allows cheats. Bots connect as any player does and get no shortcut in the protocol or in the server's checks.

What a client asks for because it joins (its view distance, its far view, its look) is the bots' `session` (step B9), apart from the behaviours and off by default, so that the recorded scenarios stay what they were. A run without it costs the server less than as many players: `config/load-test/session.ron` measures the difference.

### Amendment of 2026-12-23: the verdict looks at the whole run

The pass rule could say PASS of a run that failed (audit A07): the plateau was made of the rows with every bot connected, so the rows after some had dropped out were left out instead of failing the run, five rows were enough, and neither the ticks' lateness nor the chunks' delivery was judged. A run now passes only if:

- every bot is in game at the end, and none was missing in any row after it had joined;
- the plateau lasts at least half of what the run leaves after its warm-up;
- the ticks start on time: lateness p99 at most a quarter of a tick (8.3 ms), none more than one tick late;
- the players get their chunks: the server writes what share of its view each link has not been sent (`view_missing_per_link`, per mille of the send order, nearest first, from the first missing chunk on; constant time per link and per row). In the middle row of the plateau, half of the players miss at most 350 ‰ and all but one in a hundred at most 700 ‰.

A player who moves always misses the far edge they walk towards, so none of these is zero. The bounds of the lateness and of the chunks are starting values, to be set again from measured runs. The earlier checks are unchanged.

### Amendment of 2026-12-24: players far apart, and measured bounds

Bots all start at the spawn, so they share most of the land they reach: no run showed what a hundred players in a hundred places cost (audit A26). `cargo xtask load-test --scatter N` starts each bot N blocks from its neighbours in new land: the `load_test` build's `--scatter-players` argument writes their player rows before the world opens to anyone, refused in a world that has players. The distance is part of the plan's name, so these runs are compared among themselves.

The bounds of the chunks' delivery are now measured ones (100 bots, 8 logical cores): the middle player misses nothing and the hundredth 0 ‰ (`play`), 184 ‰ (`spread`) or 438 ‰ (`spread`, 2,000 blocks apart). A run passes with at most 100 ‰ for half of the players (350 before) and 600 ‰ for all but one in a hundred (700 before).

### Amendment of 2026-12-25: memory, bytes and trend

The verdict looked at time and delivery only (second audit, PERFORMANCE-02 and 04). It now also holds:

- the tick to `perf/budgets.json`, as before, but read there instead of written twice;
- the memory to `server-memory-per-chunk` of the same file: what the server holds in RAM beyond its first row, per loaded chunk, judged once 20,000 chunks are loaded. It is a budget of the test, not a limit in the server: the loaded chunks already follow the players;
- the simulation to `server-simulation-per-player`: its mean per player, from 50 players on, which the bench of the movement alone puts 4 to 10 times too low;
- with `--record`, the tick, the sending, the missing chunks, the memory and the bytes per player to the plan's own last runs: with three or more, a rise of more than a quarter fails, unless those runs vary as much. The run is recorded either way, so a cost that is meant becomes the usual one.

The bytes per player (`packet_bytes_per_link`) are every channel's, not the chunks' alone. They have no fixed budget until runs are recorded.

### Confirmation

- `cargo xtask deps-check` with the `game_bots` rows; a CI check that no shipped binary enables `load_test`; tests per step (listed in the report's plan).
- Called into question if a minimal bot App costs too much to run 1000 per machine pair (then a lighter bot, ADR), or if the histograms or sink cost measurable tick time at 0 bots.

## Pros and cons of the options

### Bot location
- (a) Pro: separate from the shipped client, narrow features, its own rules. Con: a new crate.
- (b) Pro: no new crate. Con: bot code in the shipped client, which must still avoid `ClientCorePlugin`'s meshing.

### Bot shape
- (a) Pro: behaves like the real client. Con: one App per bot.
- (b) Con: lightyear 0.31.0 marks the topology invalid and stops time sync, inputs and prediction; replication of all clients lands in one replicon resource.
- (c) Con: lightyear builds packets inside crate-private ECS systems and replicon has its own wire format: a rewrite of the client stack.

### Ceiling
- (a) Pro: shipped game unchanged, ADR 0020 intact. Con: a feature to keep out of releases.
- (b) Con: changes the shipped game before any measurement.
- (c) Con: a second server binary to keep in step with the first.

### Metrics export
- (a) Pro: the same server measured as shipped; useful to operators later (Veloren keeps its metrics always on). Con: one more setting.
- (b) Pro: nothing in the shipped server. Con: measures a different build.

### Memory
- (a) Pro: safe API, already in the tree. Con: larger crate than needed.
- (b) Pro: small, safe. Con: a new dependency.
- (c) Con: `unsafe` calls, forbidden by INV-04.

## Open points and references

- Research: `reports/Server load testing with bots.md` and `research_notes/Server load testing with bots/`.
- Open questions listed in the report: bot App cost, a bot without prediction, the server loop's timer resolution on Windows, replicon 0.45.9's system sets around `collect_changes`, raw bytes per link, whether lightyear's `metrics` feature breaks the server's `FORBIDDEN_DEPS`, UDP receive buffer drops, real size of a player's replicated update, run-to-run noise on this machine.
- The proposed ceiling of 1,024 and the plateau lengths are starting values, not measured.
