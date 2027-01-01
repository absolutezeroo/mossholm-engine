<!-- Maintainer note: this file is read by Codex, Copilot, Cursor, etc. and imported by CLAUDE.md.
Keep it under 150 lines. Only put here what an agent cannot guess by reading the code.
Every important "always" rule must also be enforced by a lint, a test, CI or a hook. -->

# AGENTS.md

## The project in 5 lines

- Mossholm: a voxel game engine, and the survival sandbox that is its first game (a pack like any other); realistic mechanics, plain voxel shading (ADR 0044), built for large servers (100 players with ease, 1000 as the target), in Rust (edition 2024, toolchain 1.100 pinned in `rust-toolchain.toml`). Every mechanic follows the cost model of ADR 0029 (`docs/ARCHITECTURE.md`): the server's cost follows player activity, never the size of the loaded world.
- Bevy 0.20 client (`game_client`) and authoritative headless Bevy server (`game_server`), shared simulation (`game_sim`).
- Networking: lightyear 0.31 (prediction; the client smooths the other players itself, a little in the past); postcard on the wire (ADR 0003 and 0004).
- Solo developer, French-speaking, coming from C#/.NET + Orleans: explain non-obvious Rust idioms in the commit message (in English, like the rest of the repository). Work lands on the main branch by direct pushes, without pull requests: what a review needs is in the commit message.
- **Language**: everything written into the repository is in **English**: code, identifiers, comments, doc comments, log/error messages, documentation, skills, data files and reports. Conversation and explanations with the developer are in French.
- Docs: `docs/ROADMAP.md` (what is done and what comes next, in order: read it before picking work, update it when a step finishes), `docs/ARCHITECTURE.md` (architecture and why), `docs/CODEMAP.md` (generated: every module, what it does, what uses what; read it to find where to look before searching), `docs/INVARIANTS.md`, `docs/GLOSSARY.md`, `docs/pack-reference/` (generated: what every file of a pack may hold), `docs/PITFALLS.md` (defects reviews found, and the rule that prevents each), `docs/MODDING_SURFACE.md` (what packs and scripts can do with each subject, and the questions a feature answers first), `docs/OWNER_CHECKS.md` (the one list of what waits for the owner's eyes: a step whose result must be seen adds its line there), `docs/adr/`.

## Commands

**Agents do not compile here** (the owner's rule: the machine cannot take the builds of every session). No `cargo check`, `build`, `clippy`, `test`, `run` or `xtask` unless the owner asks for it in the session: the owner runs them, and GitHub's CI builds and tests every push. Read its errors yourself rather than wait for the owner to paste them: `python tools/ci/errors.py <commit> --wait` some minutes after the push says whether it builds (`clippy`), without `--wait` what every job over by now says, tests included. A job that failed before your commit too is not yours: say so, do not mend it in passing. Never write that something builds or passes unless a run says so; before the push, write "not compiled". The commands below are for the owner, and for a session told to build.

**But for the checks that only read text**, which the owner allows every agent since 2027-01-01: `cargo xtask` followed by `quality diff`, `codemap`, `deps-check`, `env-check`, `engine-names`, `modding-surface` or `pack-reference`, and no other. They build `xtask`, which has no dependency, never Bevy nor a crate of the game. Run them before a push that changes Rust files, `codemap` and `pack-reference` without `--check` so that they write their pages, and commit those. In a worktree, `touch crates/xtask/src/main.rs` first: the binary is shared, and another tree's would answer.

Show the command you ran and its output before saying "it passes".

| Goal | Command |
|---|---|
| Fast loop (one crate) | `cargo check -p game_voxel` |
| **After a change, all at once**: format, lint, every generated file written again (families, programs, skills, configuration examples, code map, pack reference, script API, protocol pins), the checks, every test, the content report, the quality report. It goes on after a step that fails, sums up at the end and names the files to commit; what the compiler and the tests said is in `target/all.log`, which an agent reads rather than have it pasted | `cargo xtask all` |
| Check everything quickly | `cargo xtask check` |
| Format | `cargo fmt --all` (check: `cargo fmt --all --check`) |
| Lint (blocking in CI) | `cargo clippy --workspace --all-targets --locked -- -D warnings` |
| Tests | `cargo nextest run --workspace --locked` then `cargo test --doc --workspace` (nextest skips doctests). While working, run only the changed crate's: `cargo nextest run --workspace --locked -E 'package(game_sim)'` (same features, so no new Bevy build; the crates that use it are not tested: run everything once, at the end) |
| A single test | `cargo nextest run -p game_voxel palette::` (filters by module path/name) |
| Tests the ordinary run leaves out (`#[ignore]`, and many more damaged messages) | `cargo xtask long-tests` (groups `long`, `damaged`, `gpu`, `lan`; `--cases N`), after a change of a decoder, of the saves or of lightyear |
| A playtest case that failed (`docs/specs/playtesting.md`: two players on the real server, `tests/connection/chest.rs`; its trace, report and world are in `target/qa/runs/`) | `cargo xtask qa issues` groups the runs kept by what went wrong; `cargo xtask qa replay <run folder>` (`--times N`, 3 by default) plays one again and says how often it ends the same way, and what first went differently |
| insta snapshots | `cargo insta test --check`; never run `cargo insta accept`: review is done by a human |
| Dependency rules between crates, no new pair of domains of a crate that name each other, and in a crate whose domains have an order no new link that goes up in it (`crates/xtask/src/deps_check/domain_order.txt`) | `cargo xtask deps-check` |
| What a change does to the shape of the code, to read before a review: long functions, wide structs, the same code twice, new links and ways round between domains, what to test (`docs/specs/quality-report.md`; it fails for nothing it finds) | `cargo xtask quality diff` (`--base REVISION`, `origin/mossholm/foundation` by default; `--head COMMIT`, else the working tree; all of it in `target/quality/diff.json`) |
| Environment read only by the config layers (INV-22) | `cargo xtask env-check` |
| Engine code names only the engine pack's built-ins (INV-16, ADR 0039) | `cargo xtask engine-names` |
| Versioned protocol | `cargo xtask protocol-check origin/mossholm/foundation`; after a new version, `cargo xtask protocol-check --pin` (each format's golden bytes pinned to its version, checked by the tests) |
| Default config files | `cargo xtask config-template` (check: `--check`) |
| Code map (`docs/CODEMAP.md` + interactive graph `target/codemap/index.html`) | `cargo xtask codemap` (check: `--check`) |
| What each file of a pack may hold (`docs/pack-reference/`, generated from the types `game_content` reads; a new kind of file, or a function that reads a field, is listed in `crates/xtask/src/pack_reference.rs`) | `cargo xtask pack-reference` (check: `--check`, in `cargo xtask ci`) |
| What a mod's script sees and may ask (`wit/`, `docs/script-api/`, written from `game_content::script_api`) | `cargo xtask script-api` (check: `--check`, in `cargo xtask ci`) |
| Every kind of pack file and every script module has its place in `docs/MODDING_SURFACE.md` (a test too, so the CI checks it) | `cargo xtask modding-surface` |
| The script runtime's guest (`crates/game_script/guest/mossholm.wasm`, committed; after a change of its sources, of `wit/` or of the Luau release; needs wasi-sdk in `target/tools/` or `WASI_SDK_PATH`) | `cargo xtask script-guest` |
| Licenses / CVEs | `cargo deny check` |
| The game as an archive for this system (executables of the `dist` profile, packs, every licence; published nowhere) | `cargo xtask dist` (`--check`, in `cargo xtask ci`: only judges what would go in; `--private`: licences not settled or changes not committed, never to share) |
| Full CI locally | `cargo xtask ci` (fmt, clippy, nextest, clippy + debug tests with the dev feature `debug_remote`, clippy + config tests of the `load_test` build in `target/load-test` (ADR 0030), doctests, deny, deps-check, env-check, engine-names, sync-skills, config-template, codemap, pack-reference, perf budgets, families --check, grow --check, protocol-check, dist --check), then a reminder of the long tests |
| Fly benchmark (frame pacing, two builds) | `cargo build -p game --profile profiling --features debug_remote`, then `cargo xtask fly-bench target/profiling/game --label a` (one per build, alternately), then `cargo xtask fly-bench --compare target/fly-bench/fly-a-*.jsonl target/fly-bench/fly-b-*.jsonl`; skill `debug-running-game` |
| A world made to be measured (`perf/scenes/*.ron`: thousands of signals, lamps, pistons, water cells or items at work, one scene each, and `machines`, some of each) | `cargo xtask bench-world all` makes them once (`--worlds DIR`: copies to play in by hand), then `cargo xtask fly-bench <game> --suite` plays every one and prints them side by side, or `--world water --still --capture` one of them: each run begins from the same world. For flights, scene `land` (`bench-world land`, `--world land`): the generated land, its settings kept as they were that day |
| Where the time goes (ADR 0077: frames, server ticks, every system, threads, each chunk's way, in the ordinary `debug_remote` build) | `cargo xtask fly-bench ... --capture`, or F3+P (`game/capture`) in a running game; then `cargo xtask profile` (the last capture's summary; `--compare before.txt after.txt` what changed between two; `--query frames` and others in SQL, with Perfetto's `trace_processor_shell` in `target/tools/`; the timeline in `ui.perfetto.dev`) |
| Menu loop on the real game (title, options with the largest words, Solo, New world, Play, the inventory, leave, Play again, Delete, Quit; screenshots) | `cargo build -p game --features debug_remote`, then `cargo xtask menu-check target/debug/game` (opens the window about a minute: ask first; `--offscreen` opens none, ADR 0054); skill `debug-running-game` |
| Load test (ADR 0030: the `load_test` server and the bots, profiling build in `target/load-test`, pinned to separate cores, a verdict) | `cargo xtask load-test --bots 100 --threads 8 --seconds 180 --label crowd` (`--dry-run` shows the plan; the run folder is `target/load-test/runs/`; `--record` appends its numbers to `perf/history/<machine>.jsonl` and fails on a rise of more than a quarter over the earlier runs of the same plan); uses most of the CPU for minutes: ask first |
| Mesher bench | `cargo bench -p game_voxel --bench mesher` |
| Performance budgets (`perf/budgets.json`: each measured quantity, its source, budget, accepted debt and why; `reports/Performance regression tooling.md`) | `cargo xtask perf budgets --check` (in `cargo xtask ci`) |
| Performance gate (the owner's choice: by hand, after touching `game_voxel`, `game_worldgen`, light, meshing or streaming, before committing; ~2 min, machine idle, no compile running) | `cargo xtask perf gate` (the `gate` budgets' benches at high priority, judged against their budgets and the machine's last runs, a failure measured once more, the run recorded in `perf/history/<machine>.jsonl`); first time on a machine `cargo xtask perf calibrate`; a cost meant to stay `cargo xtask perf accept <id> --reason "..."`; the trend page of every machine's history `cargo xtask perf report` (`target/perf/index.html`, `LATEST.md`) |
| Content report of the content folder (a game and every pack made for it, loaded together, `--game ID` when several are installed; ids, preimage bytes, longest keys, texture layers against their caps, per block type; audit D05/D11) | `cargo xtask content-report` (`--content DIR`, default `content/`; `--out old.ron` saves it, `--against old.ron` lists what an update changed, risks marked); runs `game_content`'s `content_report` example |
| A new mod (a block, its script, a test), then its scripts played without the game (ADR 0050) | `cargo xtask mod-new <id>`, `cargo xtask mod-test <id>` (`--content DIR`, default `content/`) |
| What a block gives when it goes, and why (ADR 0092: each entry of its `drops` passed over or drawn, the numbers, where it stops, its exact odds, then how often over many blocks); and what every block and table gives on average, kept or compared with an older file | `cargo xtask loot <block[state]>` (`--by broken`, `--tool ITEM`, `--biome NAME`, `--table NAME`, `--seed N`, `--times N`, `--pack ID`, `--content DIR`), `cargo xtask loot --yields FILE` or `--against FILE`; runs `game_server`'s `loot` example |
| Block families (audit D05: a pack's `families/*.ron` written as ordinary block and appearance files; never edit a generated file) | `cargo xtask families` (check: `--check`, in `cargo xtask ci`; orphans are named, never deleted) |
| A picture of an item or a block (skill `pixel-art`) | `python tools/pixel_art/studio.py sheet NAME`, look at `target/pixel_art/NAME.png`, mend, then `install NAME --seen CODE --notes "..."`; `check` says whether the packs hold what the scripts draw, and measures it again; `report --pack` measures every block texture of the pack; the whole of it: `docs/specs/art-pipeline.md` |
| The coat of an animal or a monster (same skill, its own criteria) | `python tools/creature_models/gallery.py sheet NAME...`, look at `target/creature_models/seen_NAME.png`, mend, then `install NAME... --seen CODE --notes "..."`; `check`; `creatures.py` draws them all for review and writes in no pack |
| How an animal or a monster moves (skill `creature-animation`; done before its coat is installed, which writes the model) | `python tools/creature_models/stage.py sheet NAME...`, look at `target/creature_models/motion_NAME.png`, mend, then `seen NAME... --seen CODE --notes "..."`; `film NAME` at its speed and at a quarter of it; `check` |
| Animated textures from an existing pack (`.png.mcmeta` rewritten as our `.mossmeta`, ADR 0022; the game reads only ours) | `cargo xtask mossmeta <files> --out <pack>/assets/textures/blocks`, then copy the PNG strips beside them |
| What a world needs before it opens with the current content, without opening it (ADR 0037: missing blocks with their cells and chunks and the consent token, mixed cells with a missing half or no rule, unreadable chunks, a removal interrupted, the backups; and the slots missing for stacks past what the packs let one hold) | `cargo xtask world-check <world dir>` (`--content DIR`, default `content/`; read-only, refuses a world another process holds, non-zero when action is needed; a world on an older schema gets its block table checked, its chunks not scanned); runs `game_server`'s `world_check` example |
| Creatures lived in without the game (ADR 0097: how long and how often each deed is done, what the gauges come to, the deeds none ever did), on a flat field | `cargo xtask creature-lab <kind>[=count] ...` (`--days N`, `--floor BLOCK`, `--content DIR`; several kinds together show who hunts whom); runs `game_server`'s `creature_lab` example. What many of them cost, three runs side by side: `cargo xtask creature-lab <kind>=1000 --scene scattered\|packed\|panic\|maze\|farm` (`--seconds N`; with the machine idle) |
| World report (the whole world drawn and measured from its 2D fields: seas, ponds, distance to the sea, heights, biomes and which of them touch, cost; before committing a change of the land) | `cargo xtask world-report` (`--seeds 42,7`, `--against old-worldgen.ron` puts another settings file beside the content's, `--with PACK` adds what a pack changes of the land, `--out DIR`, default `target/world-report/`) |
| What the CI says of a commit, the errors of each job that failed, as soon as that job is over (needs `gh`, compiles nothing) | `python tools/ci/errors.py [commit]` (the last push by default; `--wait [JOB]` waits for `clippy`, or `all`; `--job WORD`; `(since <commit> or earlier)` marks an error that was there before the push) |
| Free disk space (Cargo keeps every build variant forever: hundreds of GB) | `cargo xtask target-gc` removes the artifact folders no build touched for 3 days (`--keep-days N`, `--dry-run`) in every build folder of the repository: the workspace crates' units in the main one (`$CARGO_TARGET_DIR` or `target/`), in a side one (`target/<name>/`, `target-agents/`) every unit once nothing was built there for that long, and in `$CARGO_BUILD_BUILD_DIR` each working tree's folder the same way, whole once its tree is removed; a removed one that is needed again is rebuilt. See "Working trees and build folders" |
| Run | Single player (client + integrated server): `cargo run -p game` (title, Solo). Network: `cargo run -p game_server`, then `VOXEL_CONNECT_ADDR=127.0.0.1:5000 cargo run -p game_client --features dev` (joins at once and retries until the server answers), or without the variable the title's Multiplayer screen (Join); `cargo run -p game --features dev` offers both |

Prefer `cargo xtask …` over shell scripts: it is the repository's entry point.

## Workspace map

Allowed dependencies: only towards the left of the table, as listed in "May depend on" (checked by `cargo xtask deps-check`: `ALLOWED_DEPS` in `crates/xtask/src/main.rs` mirrors this column; a dev-dependency may also use what its allowed crates are built on, itself, and the documented exceptions `game_client` → `game_server` and `game_bots` → `game_server`).

| Crate | Role | May depend on | Forbidden |
|---|---|---|---|
| `game_voxel` | coordinates, `BlockId`, block registry, paletted chunks, meshing, AO | — | Bevy |
| `game_protocol` | messages, `PROTOCOL_VERSION`, codec | `game_voxel` | Bevy, I/O |
| `game_content` | packs, manifests, validation, id assignment, content hash | `game_voxel` | Bevy, I/O |
| `game_worldgen` | world generation, pure and seeded (ADR 0015) | `game_voxel`, `game_content` | Bevy, I/O; only `game_server` uses it |
| `game_script` | runs mods' Luau scripts in a Wasm sandbox with limits (ADR 0050) | `game_content` | Bevy, I/O; never in `game_client` or `game_sim` |
| `game_sim` | deterministic `FixedUpdate` simulation | `game_voxel`, `game_protocol`, `game_content` | networking, rendering, wall clock |
| `game_net` | registration of channels/messages/replication | `game_protocol`, `game_sim` | rendering |
| `game_persistence` | SQL, migrations, the world's journal, players (items later) | `game_protocol`, `game_voxel` | Bevy |
| `game_server` (lib + bin) | authority, validation, AOI, chunk streaming, mods' scripts | all except client | rendering (`wgpu`, `bevy_render`), `game_client` |
| `game_client` (lib + bin, ADR 0018) | plain voxel rendering, input, prediction | all except persistence/server/worldgen | `sqlx`, `game_persistence`, `game_worldgen`, `game_server` |
| `game_bots` (lib + bin, ADR 0030) | load-test bots: headless clients that play the protocol | `game_voxel`, `game_protocol`, `game_content`, `game_sim`, `game_net` (dev: `game_server`) | rendering, `game_client`, `game_server`, `game_persistence`, `game_worldgen` |
| `game_profiler` | scopes, thread pools, journeys and captures: where the time goes (ADR 0077) | — | Bevy; `game_sim`, `game_voxel` and `game_worldgen` never use it (they read no clock) |
| `game_profiler_bevy` | times every system of a Bevy app for `game_profiler` (ADR 0077) | `game_profiler` | rendering |
| `game_work` | places shared by the work behind the frame, so that it leaves the frame its cores (ADR 0089) | — | Bevy; `game_sim`, `game_voxel` and `game_worldgen` never use it (it reads a clock) |
| `game` (bin, ADR 0018) | player executable: client + integrated server on its own thread (single player, open to LAN) | `game_client`, `game_server` (the only crate allowed to depend on both) and the crates they are built on | being a dependency (binary only) |
| `xtask` (bin) | automation | std only | — |

Each crate but `xtask` has its own `AGENTS.md` with its rules: read it before modifying the crate. It holds rules and pointers only (loaded into every agent's context: keep it short); how a module works goes in its `//!` doc or in the crate's `DESIGN.md`, read on demand (the small crates have none). A paragraph of a `DESIGN.md` covers one subject: past about ten lines, split it under its own heading.

**File organization**: in each crate, modules are grouped by domain in subfolders (`game_sim/src/physics/`, `game_voxel/src/chunk/`…), in Rust 2018 style: `physics.rs` declares the submodules of `physics/` (never `mod.rs`, enforced by `clippy::mod_module_files`). A domain that gains a second file becomes a folder; no empty folder "for later". On the Bevy side, one plugin per file.

**Comments** say what a thing does and why, and may name an ADR or an `INV-xx`; never a step of the roadmap or an audit finding (`S4c-5c`, `A42`): only the history explains those, and git keeps it. Take them out of a file you change.

## Non-negotiable invariants

The details, and how each rule is checked, are in `docs/INVARIANTS.md`. The numbers below are this list's, not the `INV-xx` ids of that file: cite an invariant by its `INV-xx` id (for example "nothing blocking in the tick" is INV-09).

1. **The server is authoritative.** The client sends *intents* (inputs, "break block X"), never a state ("I am at (10,10)", "I have 50 gold").
2. **Never trust the client.** Every incoming message is bounded (size, range, NaN), rate-limited, and checked (ownership, reach, cooldown) on the server side. See the `server-authority-review` skill.
3. **No `unwrap`/`expect`/`panic!`** in `game_protocol`, `game_server`, `game_persistence` outside tests, and no `[i]` indexing on data coming from the network (`.get(i)`). Invalid input yields a typed error and, if needed, a refused or throttled link (lightyear 0.31.0 cannot disconnect one client safely, #1812).
4. **No `unsafe`** (`unsafe_code = "forbid"` in the workspace). Exception only in a dedicated crate created through an ADR.
5. **Deterministic simulation** in `game_sim`: no wall clock, no unseeded RNG, no `HashMap` iteration, no I/O. Same input + same seed = same state. Positions as `i32` in 1/4096 of a block, no `sin`/`cos`/`atan2`/`powf`/`exp`/`mul_add` (ADR 0007).
6. **Network format change = `PROTOCOL_VERSION` + 1, entry in `crates/game_protocol/PROTOCOL_CHANGELOG.md`, golden test updated.** A new channel or a change of semantics also requires an ADR. Enum variants are added **at the end** only (postcard encodes the index).
7. **Item/currency operations = a single SQL transaction.** Never "remove from A" then "add to B" in two writes.
8. **Nothing blocking in the tick** (DB, files, heavy compression): go through async tasks or channels.
9. **Network/persisted identifiers = our newtypes** (`PlayerId`, `BlockId`, `ChunkPos`…), never `bevy::Entity`.
10. **Content as data, mod code on the server side.** Blocks and items come from packs (the engine pack `mossholm` and the game pack `mossholm_survival` included); only `BlockId::AIR` is fixed and a world id is never reused. Engine code never names game content: only the engine pack's built-ins, `mossholm:air` and the `mossholm.` keys (ADR 0039, `cargo xtask engine-names`). The game pack `mossholm_survival` is a mod like any other, the first one: the engine knows nothing of it. Outside tests, every crate's identifiers, string literals, config and error texts, and comments name **mechanisms** (`half_cell`, `corners`, `connected`, `tapered`, `branching`, `floor`), never game things (stone, dirt, grass, wood, oak, log, leaves, tree, ore, fence, stairs...), and examples use neutral names (`ns:block`, "a block that needs a support"); the pack's own files and the tests may name anything. The words are listed in `crates/xtask/src/engine_names/game_words.txt`, each exception with its reason in `allowed_words.txt` beside it, and checked by `cargo xtask engine-names`. The server never sends code to the client (ADR 0009 to 0013).
11. **Every tunable in a validated config file** (ADR 0020, INV-22): code default < RON file of its scope (`server.ron`, world `world.ron` locked at creation, pack, client `client.ron`) < allowlisted `VOXEL_*` variable < command line. Never a new `std::env::var` or a tunable `const` outside the config layer; no secret in a config file or a log.
12. **The server's cost follows player activity, never the loaded world** (ADR 0029, INV-30). No random ticks or sweeps over loaded blocks; a lasting process (growth, spoilage, cooling) is caught up, bounded, when observed or loaded; block updates come from events through a budgeted queue. Servers target 100 players with ease, 1000 as the goal: never raise `MAX_PLAYERS` without a load test.

## Working trees and build folders

One machine (8 cores) serves every session and agent. Each build variant of Bevy at opt-level 3 costs minutes of CPU and GBs of disk, and Cargo keeps every variant it ever built (`target/` reached 440 GB on 2026-12-22).

- **One editing session or agent = one git worktree.** Never edit a working tree that another session edits: its half-done edits break your builds and the Stop hook, and the git index is shared. Use `git worktree add .claude/worktrees/<name> -b <branch>`, and once the branch is merged, `git worktree remove` and `git branch -d`.
- **Build folders on the fast disk, intermediates per tree.** Final artifacts go to the folder `CARGO_TARGET_DIR` names, intermediates to a folder per working tree: `CARGO_BUILD_BUILD_DIR=$HOME/.cache/cargo-build/{workspace-path-hash}` (Cargo's `build.build-dir`, its template resolved per workspace path). On the owner's machine (Linux since 2026-12-23) they are `~/.cache/cargo-target/voxel-mmo` and `~/.cache/cargo-build/...`, on a btrfs disk, set in `.claude/settings.local.json` (`env`) for Claude Code; a session or a terminal without them exports both on every cargo command. One shared intermediate folder is wrong: Cargo's unit hashes for the workspace's own crates do not depend on the tree's path and freshness is by write time, so trees would build and test each other's code (it broke another session's Stop hook on 2026-12-22). A new tree does not compile the dependencies again: on the owner's machine `.git/hooks/post-checkout` (local, not versioned) shares another tree's compiled dependencies with it (reflinks) when `git worktree add` creates it, never the workspace's crates, which each tree compiles itself. A worktree that Claude Code makes itself (`EnterWorktree`) runs no git hook: before its first build, run the hook once from that worktree, `"$(git rev-parse --git-common-dir)/hooks/post-checkout" 0000000000000000000000000000000000000000 HEAD 1`. A clone without the hook builds Bevy once per tree. Final binaries are shared: before running `xtask` or a binary from a worktree, touch its `main.rs` so that this tree's build relinks it. Cargo's build lock makes concurrent builds wait for each other: one build at a time, which is what the CPU can take. The binaries the commands above name as `target/<profile>/...` (`game` for `fly-bench` and `menu-check`; `game.exe` on Windows) are then in `$CARGO_TARGET_DIR/<profile>/...`; results (`target/fly-bench`, `target/load-test/runs`, `target/codemap`...) stay in the repository's `target/`.
- **Never a build folder of your own** (`CARGO_TARGET_DIR=target/<name>`, `target-agents/`): each one rebuilds all of Bevy from zero. The one exception is `cargo xtask load-test`'s `target/load-test` (ADR 0030: a test-only feature never replaces the normal binaries).
- **Reuse the feature sets that already exist.** Each new combination of `-p` and `--features` is one more full Bevy build kept on disk. Today `cargo test`/`clippy`/`check --all-targets` and `cargo run -p game` already resolve different Bevy features (`game_sim`'s dev-dependency turns on `debug`), and `-p game_server`, `-p game_sim`, `-p game_net` and `-p game_bots` each resolve their own set. Prefer the commands of the table above; check a new combination with `cargo tree -p <crate> [--features ...] -i bevy_ecs --depth 0 -f '{f}'` before making it a habit.
- **Scratch files** (logs, scripts, backups, notes) go to your session's temporary folder, never to `target/` or the repository.
- `cargo xtask target-gc` frees what no build used for 3 days, in every build folder of the repository (the main one, the side ones, each working tree's), and at once the folder of a worktree that was removed. Run it when the disk fills, and after `git worktree remove`.

## Before writing a step

**Think of the mods first.** The game pack is one mod among others, so a feature that only the engine or that pack can change is not finished. Before the first line of a feature (a mechanic, a kind of thing, a rule, a screen), answer the questions of `docs/MODDING_SURFACE.md`, each by *yes and what*, *no and why*, or *later and its line in the roadmap*, and tell the owner the answers with the plan:

- **`.ron`**: which values and behaviours are the pack's? A number a player notices (how far, how long, how much, how often) is never a `const`.
- **Other packs**: can a second pack add, replace, take away, aim by a tag?
- **Luau**: what can a script read, hear afterwards, refuse before, ask for, and keep on it?
- **The rest**: looks, sounds and words from packs; a pack that is gone or a name that changed; `server.ron` bounds, modes, roles, commands; an example in `content/examples*` with its test.

The section of the subject in that page changes in the same commit. "No" with a reason is a good answer; a question nobody asked is a defect of the review.

Read `docs/PITFALLS.md` (defects reviews found here, by cause). Then list the step's failure modes (twice in one frame, failing half way, concurrent, interrupted, a hostile peer for network code) and write each as a test before the code; network code goes through the `server-authority-review` checklist at design time, not only in review.

## Definition of done

- `cargo fmt --all --check`, `cargo clippy … -D warnings` and `cargo nextest run --workspace` pass, output shown: by the CI's run of the commit (`tools/ci/errors.py`), or by the owner's.
- A fixed bug comes with a test that failed before. All new logic comes with tests (unit, proptest, or headless Bevy App).
- A changed reference (insta snapshot, golden bytes, golden trajectory, pinned hash) is never accepted by an agent (INV-15). The agent may write the new value so that the tests run, and lists it in the commit message, `References moved: <file>: <why>, awaiting the owner's review`, and at the top of its report. The owner reviews them in one pass before the branch is merged; the acceptance is its own commit, `Accept references: ...`.
- Docs up to date: `cargo xtask codemap` if a module, its `//!` first sentence or a use between modules changed (`cargo xtask ci` checks it), `ARCHITECTURE.md` if the architecture changes, ADR if a decision changes, `GLOSSARY.md` if a new term appears, the crate's `AGENTS.md` if a rule changes, its `DESIGN.md` if a module's behaviour changes.
- A feature: its section of `docs/MODDING_SURFACE.md` is up to date, each hole left has its `MS-..` line in the roadmap, and the message of the commit says what packs and scripts can do with it.
- One topic per commit, whatever its size: under 400 lines when the topic allows it, larger rather than cut into parts that do not build or test alone. Its message explains the "why" and the Rust idioms used.

## Do not

- Edit `Cargo.lock` by hand (use `cargo add` / `cargo update -p <crate>`), an already committed SQL migration, or `.github/workflows/` without an explicit request.
- Add a dependency outside `[workspace.dependencies]`, or re-enable Bevy's default features on the server side.
- Use `bincode` (unmaintained), `laminar` (abandoned) or a crate that targets another Bevy version.
- Mark protocol enums `#[non_exhaustive]`: it would force `_ =>` arms and hide new unhandled variants.
- Disable a lint without `#[expect(clippy::…, reason = "…")]`, weaken a test to make it pass, rerun a flaky test until it goes green.
- Read or display `.env`, `secrets/`, tokens or passwords; log personal data.
- `git push --force`, rewrite history, publish crates.
- Commit a purchased asset, or any file whose licence forbids redistribution: the repository is public (GPL-3.0-only, `LICENSE`). The purchased PrimitiveTools pack and the models derived from it stay outside it (`.gitignore`). A third-party file that may be shared gets its credit and licence in the pack's `CREDITS.md`.
- Make a server reachable beyond the local machine or the local network before the X1 security gate (lightyear 0.31.0 has known vulnerabilities, ADR 0003, INV-20).
- Make large unrequested refactors. When in doubt about a rule, ask rather than guess.

## Skills (detailed procedures)

In `.agents/skills/<name>/SKILL.md`, with an identical copy in `.claude/skills/`. After modifying `.agents/skills`, run `cargo xtask sync-skills`.

- `rust-workspace-conventions`: crates, dependencies, errors, lints, idioms (C# reference points).
- `add-network-message`: new client/server message end to end.
- `add-gameplay-system`: deterministic ECS system in `game_sim`.
- `voxel-chunk-work`: storage, palette, meshing, AO, remeshing neighbors.
- `voxel-shading`: the base rendering's plain voxel shading (ADR 0044), terrain and character materials, light, fog.
- `server-authority-review`: anti-cheat checklist for every client input path.
- `persistence-change`: migrations, item transactions, anti-duplication.
- `netcode-prediction`: prediction, reconciliation, interpolation.
- `write-adr`: write or supersede an ADR.
- `bevy-upgrade`: upgrading Bevy and its ecosystem.
- `performance-profiling`: budgets, tracy/puffin, benchmarks.
- `testing-strategy`: which test to write, nextest, proptest, insta, headless, bots, netem.
- `pixel-art`: items', blocks' and animals' pictures (`tools/pixel_art/`, `tools/creature_models/`): shapes by hand, shared ramps, coats laid on the body, and the sheet that must be looked at before a picture enters a pack.
- `creature-animation`: how animals and monsters move (`tools/animation/`, `tools/creature_models/stage.py`): gaits, feet that hold the ground, what each kind does by itself, and the motion sheet that must be looked at.
- `voxel-character-art`: the blocky player character of ADR 0043 and its looks (generator in `tools/character_models/`, skin layers, tint channels, overlays, face, clips, glb, review sheets) and held items.
- `debug-running-game`: drive the running client from a shell through the local debug channel (feature `debug_remote`): status, screenshots, free camera, keys, heading, JSONL telemetry, the `cargo xtask fly-bench` flight benchmark, trace recipes.
