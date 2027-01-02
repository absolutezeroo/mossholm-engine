<!-- Maintainer note: this file is read by Codex, Copilot, Cursor, etc. and imported by CLAUDE.md.
Keep it under 24 KiB (Codex reads 32 KiB of these files in all): details of a command go to docs/COMMANDS.md. Only put here what an agent cannot guess by reading the code.
Every important "always" rule must also be enforced by a lint, a test, CI or a hook. -->

# AGENTS.md

## The project in 5 lines

- Mossholm: a voxel game engine, and the survival sandbox that is its first game (a pack like any other); realistic mechanics, plain voxel shading (ADR 0044), built for large servers (100 players with ease, 1000 as the target), in Rust (edition 2024, toolchain 1.100 pinned in `rust-toolchain.toml`). Every mechanic follows the cost model of ADR 0029 (`docs/ARCHITECTURE.md`): the server's cost follows player activity, never the size of the loaded world.
- Bevy 0.20 client (`game_client`) and authoritative headless Bevy server (`game_server`), shared simulation (`game_sim`).
- Networking: lightyear 0.31 (prediction; the client smooths the other players itself, a little in the past); postcard on the wire (ADR 0003 and 0004).
- Solo developer, French-speaking, coming from C#/.NET + Orleans: explain non-obvious Rust idioms in the commit message (in English, like the rest of the repository). Work lands on the main branch by direct pushes, without pull requests: what a review needs is in the commit message.
- **Language**: everything written into the repository is in **English**: code, identifiers, comments, doc comments, log/error messages, documentation, skills, data files and reports. Conversation and explanations with the developer are in French.
- Docs: `docs/ROADMAP.md` (what is done and what comes next, in order: read it before picking work, update it when a step finishes), `docs/ARCHITECTURE.md` (architecture and why), `docs/CODEMAP.md` (generated: every module, what it does, what uses what; read it to find where to look before searching), `docs/COMMANDS.md` (every command in full), `docs/INVARIANTS.md`, `docs/GLOSSARY.md`, `docs/pack-reference/` (generated: what every file of a pack may hold), `docs/PITFALLS.md` (defects reviews found, and the rule that prevents each), `docs/MODDING_SURFACE.md` (what packs and scripts can do with each subject, and the questions a feature answers first), `docs/OWNER_CHECKS.md` (the one list of what waits for the owner's eyes: a step whose result must be seen adds its line there), `docs/adr/`.

## Commands

**Agents do not compile here** (the owner's rule: the machine cannot take the builds of every session). No `cargo check`, `build`, `clippy`, `test`, `run` or `xtask` unless the owner asks for it in the session: the owner runs them, and GitHub's CI builds and tests every push. Read its errors yourself rather than wait for the owner to paste them: `python tools/ci/errors.py <commit> --wait` some minutes after the push says whether it builds (`clippy`), without `--wait` what every job over by now says, tests included. A job that failed before your commit too is not yours: say so, do not mend it in passing. Never write that something builds or passes unless a run says so; before the push, write "not compiled". The commands below are for the owner, and for a session told to build.

**But for the checks that only read text**, which the owner allows every agent since 2027-01-01: `cargo xtask` followed by `quality diff`, `codemap`, `deps-check`, `env-check`, `engine-names`, `modding-surface` or `pack-reference`, and no other. They build `xtask`, which has no dependency, never Bevy nor a crate of the game. Run them before a push that changes Rust files, `codemap` and `pack-reference` without `--check` so that they write their pages, and commit those. In a worktree, `touch crates/xtask/src/main.rs` first: the binary is shared, and another tree's would answer.

Show the command you ran and its output before saying "it passes".

Options, results and details of every command: `docs/COMMANDS.md`. Read its row before using one or giving it to the owner. Prefer `cargo xtask …` over shell scripts: it is the repository's entry point.

| Goal | Command |
|---|---|
| **After a change, all at once**: format, lint, generated files, checks, tests, reports; its output is in `target/all.log`, which an agent reads rather than have it pasted | `cargo xtask all` |
| Fast loop; everything, quickly | `cargo check -p game_voxel`; `cargo xtask check` |
| Format; lint (blocking in CI) | `cargo fmt --all`; `cargo clippy --workspace --all-targets --locked -- -D warnings` |
| Tests, of one crate while working, of everything at the end | `cargo nextest run --workspace --locked` (`-E 'package(game_sim)'`), then `cargo test --doc --workspace` |
| The long tests, after a change of a decoder, the saves or lightyear | `cargo xtask long-tests` |
| insta snapshots | `cargo insta test --check`; never `cargo insta accept`: a human reviews |
| Full CI locally; what GitHub's says of a commit | `cargo xtask ci`; `python tools/ci/errors.py [commit]` (`(since <commit> or earlier)`: was there before the push) |
| Shape of a change, before a review (fails for nothing it finds) | `cargo xtask quality diff` |
| Links between crates and domains; environment (INV-22); game words in the engine (INV-16) | `cargo xtask deps-check`; `env-check`; `engine-names` |
| Protocol version and golden bytes | `cargo xtask protocol-check origin/mossholm/foundation` (`--pin`) |
| Generated files, never edited by hand (`--check` only compares) | `cargo xtask codemap`, `pack-reference`, `script-api`, `config-template`, `families`; `script-guest` (has no `--check`) |
| Modding page complete; the content measured, or against an older one | `cargo xtask modding-surface`; `content-report` |
| A new mod, its scripts played; what a block gives, and why | `cargo xtask mod-new <id>`, `mod-test <id>`; `loot <block>` |
| Pictures, coats, motion: look at the sheet before `install` (skills `pixel-art`, `creature-animation`) | `python tools/pixel_art/studio.py`, `tools/creature_models/gallery.py`, `stage.py`; `cargo xtask mossmeta` |
| A new animal out of a description: body, coat and motion at once (`docs/specs/model-studio.md`) | `python tools/creature_models/atelier.py sheet <name>` |
| A world before it opens; the land drawn, before committing a change of it; creatures without the game | `cargo xtask world-check <dir>`; `world-report`; `creature-lab <kind>` |
| A playtest that failed; what the items of a pack promise, played, and what nobody checked | `cargo xtask qa issues`, `qa replay <run>`; `qa content [pack]` |
| Performance gate, by hand after touching `game_voxel`, `game_worldgen`, light, meshing or streaming, machine idle | `cargo xtask perf gate` (`perf budgets --check`, `accept`, `report`) |
| Frames, ticks, where the time goes; worlds made for it | `cargo xtask fly-bench`, `profile`; `bench-world` |
| On the real game or most of the CPU: **ask first** | `cargo xtask menu-check`; `load-test` |
| Disk, licences, archive | `cargo xtask target-gc`; `cargo deny check`; `cargo xtask dist` |
| Run: solo; network | `cargo run -p game`; `cargo run -p game_server` then `VOXEL_CONNECT_ADDR=127.0.0.1:5000 cargo run -p game_client --features dev` |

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

**File organization**: in each crate, modules are grouped by domain in subfolders (`game_sim/src/physics/`, `game_voxel/src/chunk/`…), in Rust 2018 style: `physics.rs` declares the submodules of `physics/` (never `mod.rs`, enforced by `clippy::mod_module_files`). A domain that gains a second file becomes a folder; no empty folder "for later". A new top-level module takes its place in `crates/xtask/src/deps_check/domain_order.txt`, above what it uses. On the Bevy side, one plugin per file.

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

One machine (8 cores) serves every session and agent, and each build variant of Bevy costs minutes and GBs. How the folders are set up, and why: `docs/COMMANDS.md`, "Build folders".

- **One editing session or agent = one git worktree.** Never edit a working tree that another session edits: its half-done edits break your builds and the Stop hook, and the git index is shared. Use `git worktree add .claude/worktrees/<name> -b <branch>`, and once the branch is merged, `git worktree remove` and `git branch -d`.
- **Final artifacts are shared, intermediates are per tree** (`CARGO_TARGET_DIR`, `CARGO_BUILD_BUILD_DIR`: export both when your session lacks them, never one intermediate folder for two trees). So before running `xtask` or a binary from a worktree, touch its `main.rs`: this tree's build relinks it. In a worktree made by `EnterWorktree`, run the `post-checkout` hook before the first build.
- **Never a build folder of your own** (`CARGO_TARGET_DIR=target/<name>`, `target-agents/`): each one rebuilds all of Bevy from zero. The one exception is `cargo xtask load-test`'s `target/load-test` (ADR 0030: a test-only feature never replaces the normal binaries).
- **Reuse the feature sets that already exist**: a new combination of `-p` and `--features` is one more full Bevy build. Prefer the commands above.
- **Scratch files** (logs, scripts, backups, notes) go to your session's temporary folder, never to `target/` or the repository.
- `cargo xtask target-gc` frees what no build used for 3 days, and at once the folder of a removed worktree: run it when the disk fills, and after `git worktree remove`.

## Before writing a step

**Think of the mods first.** The game pack is one mod among others, so a feature that only the engine or that pack can change is not finished. Before the first line of a feature (a mechanic, a kind of thing, a rule, a screen), answer the questions of `docs/MODDING_SURFACE.md`, each by *yes and what*, *no and why*, or *later and its line in the roadmap*, and tell the owner the answers with the plan:

- **`.ron`**: which values and behaviours are the pack's? A number a player notices (how far, how long, how much, how often) is never a `const`.
- **Other packs**: can a second pack add, replace, take away, aim by a tag?
- **Luau**: what can a script read, hear afterwards, refuse before, ask for, and keep on it?
- **The rest**: looks, sounds and words from packs; a pack that is gone or a name that changed; `server.ron` bounds, modes, roles, commands; an example in `content/examples*` with its test.

The section of the subject in that page changes in the same commit. "No" with a reason is a good answer; a question nobody asked is a defect of the review.

**Find who owns the behaviour** (`docs/CODEMAP.md`, then `LSP`), and search for something that does it already. Say in the plan which domain it goes in and why, and the simplest thing that works.

Read `docs/PITFALLS.md` (defects reviews found here, by cause). Then list the step's failure modes (twice in one frame, failing half way, concurrent, interrupted, a hostile peer for network code) and write each as a test before the code; network code goes through the `server-authority-review` checklist at design time, not only in review.

## Definition of done

- `cargo fmt --all --check`, `cargo clippy … -D warnings` and `cargo nextest run --workspace` pass, output shown: by the CI's run of the commit (`tools/ci/errors.py`), or by the owner's.
- Read your own diff, then `target/quality/diff.json` (`cargo xtask quality diff`). Each REVIEW signal is mended or answered in one line of the commit message. What is not solved is said.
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
- `pixel-art`: items', blocks' and animals' pictures (`tools/pixel_art/`, `tools/creature_models/`): drawing by parts and curves or by grids, shared ramps, coats laid on the body, and the sheet that must be looked at before a picture enters a pack.
- `creature-animation`: how animals and monsters move (`tools/animation/`, `tools/creature_models/stage.py`): gaits, feet that hold the ground, what each kind does by itself, and the motion sheet that must be looked at.
- `voxel-character-art`: the blocky player character of ADR 0043 and its looks (generator in `tools/character_models/`, skin layers, tint channels, overlays, face, clips, glb, review sheets) and held items.
- `debug-running-game`: drive the running client from a shell through the local debug channel (feature `debug_remote`): status, screenshots, free camera, keys, heading, JSONL telemetry, the `cargo xtask fly-bench` flight benchmark, trace recipes.
